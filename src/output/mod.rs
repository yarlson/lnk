use std::io::{self, Write};

use crate::error::LnkError;

pub const SHORT_ABOUT: &str = "🔗 Dotfiles, linked. No fluff.";

pub const LONG_ABOUT: &str = "\
🔗 Lnk - Git-native dotfiles management.

Move dotfiles into a Git-managed repo, symlink them back, and keep common,
host-specific, and bootstrap workflows synced with plain Git.";

pub const EXAMPLES: &str = "\
✨ Examples:
  lnk init                           # Fresh start
  lnk init -r <repo-url>             # Clone existing dotfiles (runs bootstrap automatically)
  lnk add ~/.vimrc ~/.bashrc         # Start managing common files
  lnk add --recursive ~/.config/nvim # Add directory contents individually
  lnk add --dry-run ~/.gitconfig     # Preview changes without applying
  lnk add --host work ~/.ssh/config  # Manage host-specific files
  lnk list --all                     # Show all configurations
  lnk pull --host work               # Pull host-specific changes
  lnk push \"setup complete\"          # Sync to remote
  lnk bootstrap                      # Run bootstrap script manually
  lnk cd                             # Open a shell in the lnk repository";

pub const COLOR_RED: &str = "\x1b[31m";
pub const COLOR_YELLOW: &str = "\x1b[33m";
pub const COLOR_CYAN: &str = "\x1b[36m";
pub const COLOR_GRAY: &str = "\x1b[90m";
pub const COLOR_BRIGHT_GREEN: &str = "\x1b[1;32m";
pub const COLOR_BRIGHT_YELLOW: &str = "\x1b[1;33m";
pub const COLOR_BRIGHT_RED: &str = "\x1b[1;31m";

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct OutputStyle {
    pub colors: bool,
    pub emoji: bool,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Message {
    pub text: String,
    pub color: Option<&'static str>,
    pub emoji: Option<&'static str>,
    pub bold: bool,
}

impl Message {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            color: None,
            emoji: None,
            bold: false,
        }
    }

    pub fn emoji(mut self, emoji: &'static str) -> Self {
        self.emoji = Some(emoji);
        self
    }

    pub fn color(mut self, color: &'static str) -> Self {
        self.color = Some(color);
        self
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
}

pub fn success(text: impl Into<String>) -> Message {
    Message::new(text)
        .emoji("✅")
        .color(COLOR_BRIGHT_GREEN)
        .bold()
}

pub fn warning(text: impl Into<String>) -> Message {
    Message::new(text)
        .emoji("⚠️")
        .color(COLOR_BRIGHT_YELLOW)
        .bold()
}

pub fn error_message(text: impl Into<String>) -> Message {
    Message::new(text).emoji("❌")
}

pub fn info(text: impl Into<String>) -> Message {
    Message::new(text).emoji("💡").color(COLOR_YELLOW)
}

pub fn target(text: impl Into<String>) -> Message {
    Message::new(text).emoji("🎯").bold()
}

pub fn rocket(text: impl Into<String>) -> Message {
    Message::new(text).emoji("🚀").bold()
}

pub fn sparkles(text: impl Into<String>) -> Message {
    Message::new(text).emoji("✨").bold()
}

pub fn link(text: impl Into<String>) -> Message {
    Message::new(text).emoji("🔗").color(COLOR_CYAN)
}

pub fn bold(text: impl Into<String>) -> Message {
    Message::new(text).bold()
}

pub fn colored(text: impl Into<String>, color: &'static str) -> Message {
    Message::new(text).color(color)
}

pub struct Writer<W> {
    out: W,
    style: OutputStyle,
    quiet: bool,
    err: Option<io::Error>,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W, style: OutputStyle, quiet: bool) -> Self {
        Self {
            out,
            style,
            quiet,
            err: None,
        }
    }

    pub fn write(&mut self, message: Message) -> &mut Self {
        if self.err.is_some() || self.quiet {
            return self;
        }

        let mut output = String::new();
        if self.style.emoji
            && let Some(emoji) = message.emoji
        {
            output.push_str(emoji);
            output.push(' ');
        }

        if self.style.colors {
            if message.bold {
                output.push_str("\x1b[1m");
            }
            if let Some(color) = message.color {
                output.push_str(color);
            }
        }

        output.push_str(&message.text);

        if self.style.colors && (message.bold || message.color.is_some()) {
            output.push_str("\x1b[0m");
        }

        if let Err(err) = write!(self.out, "{output}") {
            self.err = Some(err);
        }
        self
    }

    pub fn write_str(&mut self, text: &str) -> &mut Self {
        if self.err.is_some() || self.quiet {
            return self;
        }

        if let Err(err) = write!(self.out, "{text}") {
            self.err = Some(err);
        }
        self
    }

    /// Writes bytes unchanged, for content that need not be UTF-8.
    pub fn write_bytes(&mut self, bytes: &[u8]) -> &mut Self {
        if self.err.is_some() || self.quiet {
            return self;
        }

        if let Err(err) = self.out.write_all(bytes) {
            self.err = Some(err);
        }
        self
    }

    pub fn flush(&mut self) -> &mut Self {
        if self.err.is_none()
            && let Err(err) = self.out.flush()
        {
            self.err = Some(err);
        }
        self
    }

    pub fn writeln(&mut self, message: Message) -> &mut Self {
        self.write(message).write_str("\n")
    }

    pub fn err(&self) -> Option<&io::Error> {
        self.err.as_ref()
    }

    pub fn colors(&self) -> bool {
        self.style.colors
    }

    pub fn quiet(&self) -> bool {
        self.quiet
    }
}

pub fn render_error<W: Write>(writer: &mut Writer<W>, err: &LnkError) {
    writer.write(error_message(err.message()));
    if let Some(path) = err.path() {
        writer
            .write_str("\n   ")
            .write(colored(path.display().to_string(), COLOR_RED));
    }
    if let Some(suggestion) = err.suggestion() {
        writer.write_str("\n   ").write(info(suggestion));
    }
    writer.write_str("\n");
}

#[cfg(test)]
mod tests {
    use super::{
        COLOR_RED, OutputStyle, Writer, colored, error_message, info, render_error, success,
    };
    use crate::error::{ErrorKind, LnkError};

    #[test]
    fn writer_applies_color_and_emoji() {
        let mut buf = Vec::new();
        let mut writer = Writer::new(
            &mut buf,
            OutputStyle {
                colors: true,
                emoji: true,
            },
            false,
        );

        writer.write(success("ok")).write(colored("red", COLOR_RED));

        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "✅ \x1b[1m\x1b[1;32mok\x1b[0m\x1b[31mred\x1b[0m"
        );
    }

    #[test]
    fn writer_suppresses_all_output_when_quiet() {
        let mut buf = Vec::new();
        let mut writer = Writer::new(
            &mut buf,
            OutputStyle {
                colors: true,
                emoji: true,
            },
            true,
        );

        writer
            .writeln(error_message("failed"))
            .write(info("try again"))
            .write(colored("/tmp/lnk", COLOR_RED));

        assert!(writer.quiet());
        drop(writer);
        assert_eq!(buf, Vec::<u8>::new());
    }

    #[test]
    fn render_error_uses_one_structured_path() {
        let mut buf = Vec::new();
        let mut writer = Writer::new(
            &mut buf,
            OutputStyle {
                colors: false,
                emoji: false,
            },
            false,
        );
        let err = LnkError::new(ErrorKind::Environment, "failed")
            .with_path("/tmp/lnk")
            .with_suggestion("try again");

        render_error(&mut writer, &err);

        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "failed\n   /tmp/lnk\n   try again\n"
        );
    }

    #[test]
    fn message_without_formatting_writes_plain_text() {
        let mut buf = Vec::new();
        let mut writer = Writer::new(
            &mut buf,
            OutputStyle {
                colors: true,
                emoji: true,
            },
            false,
        );

        writer.write(super::Message::new("plain"));

        assert_eq!(String::from_utf8(buf).unwrap(), "plain");
    }
}
