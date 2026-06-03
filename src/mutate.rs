use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    error::{LnkError, Result},
    fs::{FileSystem, SymlinkStatus, normalize_absolute, storage_path_for_relative},
    git::Git,
    paths::{HostScope, ManagedPathContext, RepoPath},
    tracker::Tracker,
};

const PROGRESS_THRESHOLD: usize = 10;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct MutationService {
    git: Git,
    repo_path: RepoPath,
    tracker: Tracker,
    host_scope: HostScope,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct AddInfo {
    pub files: Vec<PathBuf>,
}

type Progress<'a> = Option<&'a mut dyn FnMut(usize, usize, &Path)>;

#[derive(Debug, Clone, Eq, PartialEq)]
struct ValidatedFile {
    source: PathBuf,
    relative_path: PathBuf,
    storage_path: PathBuf,
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct RollbackAction {
    source: PathBuf,
    storage_path: PathBuf,
    relative_path: String,
}

impl MutationService {
    pub fn new(repo_path: RepoPath, host_scope: HostScope) -> Self {
        Self {
            git: Git::new(repo_path.as_path()),
            tracker: Tracker::new(repo_path.clone(), host_scope.clone()),
            repo_path,
            host_scope,
        }
    }

    pub fn preview_add(&self, paths: &[String], recursive: bool) -> Result<Vec<PathBuf>> {
        self.ensure_initialized()?;
        let files = self.collect_add_files(paths, recursive)?;
        self.validate_files(&files)?;
        Ok(files)
    }

    pub fn add(
        &self,
        paths: &[String],
        recursive: bool,
        mut progress: Progress<'_>,
    ) -> Result<AddInfo> {
        self.ensure_initialized()?;
        let files = self.collect_add_files(paths, recursive)?;
        let validated = self.validate_files(&files)?;
        let use_progress = progress.is_some() && validated.len() > PROGRESS_THRESHOLD;
        let rollback = self.process_files(&validated, &mut progress, use_progress)?;
        if let Err(err) = self.commit_files(&validated, recursive) {
            rollback_all(&rollback, &self.tracker);
            return Err(err);
        }

        Ok(AddInfo { files })
    }

    pub fn remove(&self, path: &str) -> Result<()> {
        self.ensure_initialized()?;
        let ctx = self.path_context()?;
        let source = normalize_absolute(&ctx.current_dir.join(path));
        let relative_path = relative_string(ctx.relative_path_for(&source))?;
        self.ensure_tracked(&relative_path)?;
        let expected_target =
            storage_path_for_relative(self.tracker.host_storage_path(), &relative_path)?;
        match FileSystem::symlink_status(&source, &expected_target)? {
            SymlinkStatus::Valid => {}
            SymlinkStatus::Missing => {
                return Err(LnkError::filesystem("file or directory not found").with_path(&source));
            }
            SymlinkStatus::NotSymlink | SymlinkStatus::Stale { .. } => {
                return Err(LnkError::not_managed(&source));
            }
        }

        let target = fs::read_link(&source)
            .map_err(|err| {
                LnkError::filesystem(format!("failed to read symlink: {err}")).with_path(&source)
            })
            .map(|target| resolve_link_target(&source, &target))?;

        fs::remove_file(&source).map_err(|err| {
            LnkError::filesystem(format!("failed to remove symlink: {err}")).with_path(&source)
        })?;
        self.tracker.remove_managed_item(&relative_path)?;
        if let Err(err) = self.commit_remove(&relative_path) {
            self.rollback_remove(&source, &target, &relative_path);
            return Err(err);
        }
        FileSystem::move_path(&target, &source)
    }

    pub fn remove_force(&self, path: &str) -> Result<()> {
        self.ensure_initialized()?;
        let ctx = self.path_context()?;
        let source = normalize_absolute(&ctx.current_dir.join(path));
        let relative_path = relative_string(ctx.relative_path_for(&source))?;
        self.ensure_tracked(&relative_path)?;

        let _ = fs::remove_file(&source);
        self.tracker.remove_managed_item(&relative_path)?;
        let git_path = self.git_path(&relative_path);
        let _ = self.git.remove(&git_path);
        self.git.add(&self.tracker.lnk_file_name())?;
        self.git
            .commit(&format!("lnk: force removed {}", basename(&relative_path)))?;

        let storage_path =
            storage_path_for_relative(self.tracker.host_storage_path(), relative_path)?;
        remove_existing_path(&storage_path)
    }

    fn collect_add_files(&self, paths: &[String], recursive: bool) -> Result<Vec<PathBuf>> {
        let current_dir = std::env::current_dir().map_err(|err| {
            LnkError::environment(format!("failed to get current directory: {err}"))
        })?;
        let mut files = Vec::new();
        for path in paths {
            let absolute = normalize_absolute(&current_dir.join(path));
            let metadata = fs::metadata(&absolute).map_err(|err| {
                LnkError::filesystem(format!("failed to stat path: {err}")).with_path(&absolute)
            })?;
            if metadata.is_dir() && recursive {
                collect_directory_files(&absolute, &mut files)?;
            } else {
                files.push(absolute);
            }
        }

        if files.is_empty() {
            return Err(LnkError::filesystem("no files found to add"));
        }
        Ok(files)
    }

    fn validate_files(&self, files: &[PathBuf]) -> Result<Vec<ValidatedFile>> {
        let ctx = self.path_context()?;
        let managed = self
            .tracker
            .managed_items()?
            .into_iter()
            .collect::<BTreeSet<_>>();
        let mut seen = BTreeSet::new();
        let mut validated = Vec::with_capacity(files.len());

        for source in files {
            FileSystem::validate_file_for_add(source)?;
            let relative_path = ctx.relative_path_for(source);
            let relative = relative_string(&relative_path)?;
            if managed.contains(&relative) || !seen.insert(relative.clone()) {
                return Err(LnkError::already_managed(relative));
            }
            let storage_path =
                storage_path_for_relative(self.tracker.host_storage_path(), &relative)?;
            if path_exists(&storage_path)? {
                return Err(LnkError::filesystem("storage path already exists")
                    .with_path(&storage_path)
                    .with_suggestion("remove the existing repo copy or use lnk rm first"));
            }
            validated.push(ValidatedFile {
                source: source.clone(),
                relative_path,
                storage_path,
            });
        }

        Ok(validated)
    }

    fn process_files(
        &self,
        files: &[ValidatedFile],
        progress: &mut Progress<'_>,
        use_progress: bool,
    ) -> Result<Vec<RollbackAction>> {
        let mut rollback = Vec::new();

        for (index, file) in files.iter().enumerate() {
            if use_progress && let Some(callback) = progress.as_deref_mut() {
                callback(index + 1, files.len(), &file.source);
            }

            let relative = relative_string(&file.relative_path)?;
            if let Err(err) = self.process_file(file, &relative) {
                rollback_all(&rollback, &self.tracker);
                return Err(err);
            }
            rollback.push(RollbackAction {
                source: file.source.clone(),
                storage_path: file.storage_path.clone(),
                relative_path: relative,
            });
        }

        Ok(rollback)
    }

    fn process_file(&self, file: &ValidatedFile, relative: &str) -> Result<()> {
        FileSystem::move_path(&file.source, &file.storage_path)?;
        if let Err(err) = FileSystem::create_relative_symlink(&file.storage_path, &file.source) {
            let _ = FileSystem::move_path(&file.storage_path, &file.source);
            return Err(err);
        }
        if let Err(err) = self.tracker.add_managed_item(relative) {
            let _ = fs::remove_file(&file.source);
            let _ = FileSystem::move_path(&file.storage_path, &file.source);
            return Err(err);
        }
        Ok(())
    }

    fn commit_files(&self, files: &[ValidatedFile], recursive: bool) -> Result<()> {
        for file in files {
            self.git
                .add(&self.git_path(&relative_string(&file.relative_path)?))?;
        }
        self.git.add(&self.tracker.lnk_file_name())?;

        let message = if files.len() == 1 && !recursive {
            format!(
                "lnk: added {}",
                basename(&relative_string(&files[0].relative_path)?)
            )
        } else if recursive {
            format!("lnk: added {} files recursively", files.len())
        } else {
            format!("lnk: added {} files", files.len())
        };
        self.git.commit(&message)
    }

    fn ensure_tracked(&self, relative_path: &str) -> Result<()> {
        if self
            .tracker
            .managed_items()?
            .iter()
            .any(|item| item == relative_path)
        {
            Ok(())
        } else {
            Err(LnkError::not_managed(relative_path))
        }
    }

    fn ensure_initialized(&self) -> Result<()> {
        if self.git.is_git_repository() {
            Ok(())
        } else {
            Err(LnkError::not_initialized())
        }
    }

    fn path_context(&self) -> Result<ManagedPathContext> {
        Ok(ManagedPathContext {
            repo_path: self.repo_path.clone(),
            host_scope: self.host_scope.clone(),
            home_dir: home_dir()?,
            current_dir: std::env::current_dir().map_err(|err| {
                LnkError::environment(format!("failed to get current directory: {err}"))
            })?,
        })
    }

    fn git_path(&self, relative_path: &str) -> String {
        match &self.host_scope {
            HostScope::Common => relative_path.to_owned(),
            HostScope::Host(host) => format!("{}.lnk/{relative_path}", host.as_str()),
        }
    }

    fn commit_remove(&self, relative_path: &str) -> Result<()> {
        self.git.remove(&self.git_path(relative_path))?;
        self.git.add(&self.tracker.lnk_file_name())?;
        self.git
            .commit(&format!("lnk: removed {}", basename(relative_path)))
    }

    fn rollback_remove(&self, source: &Path, target: &Path, relative_path: &str) {
        let _ = self.tracker.add_managed_item(relative_path);
        let _ = FileSystem::create_relative_symlink(target, source);
        let _ = self.git.add(&self.git_path(relative_path));
        let _ = self.git.add(&self.tracker.lnk_file_name());
    }
}

fn collect_directory_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries = fs::read_dir(dir)
        .map_err(|err| {
            LnkError::filesystem(format!("failed to walk directory: {err}")).with_path(dir)
        })?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|err| {
            LnkError::filesystem(format!("failed to walk directory: {err}")).with_path(dir)
        })?;
    entries.sort_by_key(|entry| entry.path());

    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|err| {
            LnkError::filesystem(format!("failed to walk directory: {err}")).with_path(&path)
        })?;
        if metadata.is_dir() {
            collect_directory_files(&path, files)?;
        } else if metadata.is_file() || metadata.file_type().is_symlink() {
            files.push(path);
        }
    }
    Ok(())
}

fn rollback_all(actions: &[RollbackAction], tracker: &Tracker) {
    for action in actions.iter().rev() {
        let _ = remove_existing_path(&action.source);
        let _ = tracker.remove_managed_item(&action.relative_path);
        let _ = FileSystem::move_path(&action.storage_path, &action.source);
    }
}

fn remove_existing_path(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            fs::remove_dir_all(path).map_err(|err| {
                LnkError::filesystem(format!("failed to remove path: {err}")).with_path(path)
            })
        }
        Ok(_) => fs::remove_file(path).map_err(|err| {
            LnkError::filesystem(format!("failed to remove path: {err}")).with_path(path)
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => {
            Err(LnkError::filesystem(format!("failed to check path: {err}")).with_path(path))
        }
    }
}

fn path_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => {
            Err(LnkError::filesystem(format!("failed to check path: {err}")).with_path(path))
        }
    }
}

fn relative_string(path: impl AsRef<Path>) -> Result<String> {
    path.as_ref()
        .to_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            LnkError::filesystem("managed path is not valid UTF-8").with_path(path.as_ref())
        })
}

fn basename(relative_path: &str) -> &str {
    Path::new(relative_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(relative_path)
}

fn resolve_link_target(link_path: &Path, target: &Path) -> PathBuf {
    let absolute = if target.is_absolute() {
        target.to_path_buf()
    } else {
        link_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(target)
    };
    normalize_absolute(&absolute)
}

fn home_dir() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| LnkError::environment("home directory is unavailable"))
}
