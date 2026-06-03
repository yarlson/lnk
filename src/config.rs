use crate::{
    error::{LnkError, Result},
    output::OutputStyle,
};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ColorMode {
    Auto,
    Always,
    Never,
}

impl ColorMode {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "auto" => Ok(Self::Auto),
            "always" => Ok(Self::Always),
            "never" => Ok(Self::Never),
            _ => Err(LnkError::invalid_color(value)),
        }
    }

    pub fn enabled(self, no_color: bool, is_terminal: bool) -> bool {
        match self {
            Self::Auto => !no_color && is_terminal,
            Self::Always => true,
            Self::Never => false,
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum EmojiMode {
    Enabled,
    Disabled,
}

impl EmojiMode {
    pub fn enabled(self) -> bool {
        self == Self::Enabled
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct CliConfig {
    color_mode: ColorMode,
    emoji_mode: EmojiMode,
}

impl CliConfig {
    pub fn new(color_mode: ColorMode, emoji_mode: EmojiMode) -> Self {
        Self {
            color_mode,
            emoji_mode,
        }
    }

    pub fn output_style(self, no_color: bool, is_terminal: bool) -> OutputStyle {
        OutputStyle {
            colors: self.color_mode.enabled(no_color, is_terminal),
            emoji: self.emoji_mode.enabled(),
        }
    }

    pub fn color_mode(self) -> ColorMode {
        self.color_mode
    }

    pub fn emoji_mode(self) -> EmojiMode {
        self.emoji_mode
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct CliSettings {
    pub config: CliConfig,
    pub quiet: bool,
}

impl CliSettings {
    pub fn from_flags(flags: CliFlagValues<'_>) -> Result<Self> {
        let color_mode = ColorMode::parse(flags.colors)?;
        let emoji_mode = if flags.no_emoji {
            EmojiMode::Disabled
        } else {
            EmojiMode::Enabled
        };

        Ok(Self {
            config: CliConfig::new(color_mode, emoji_mode),
            quiet: flags.quiet,
        })
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct CliFlagValues<'a> {
    pub colors: &'a str,
    pub no_emoji: bool,
    pub quiet: bool,
}

#[cfg(test)]
mod tests {
    use super::{CliFlagValues, CliSettings, ColorMode, EmojiMode};
    use crate::error::ErrorKind;

    #[test]
    fn parses_color_modes() {
        assert_eq!(ColorMode::parse("auto").unwrap(), ColorMode::Auto);
        assert_eq!(ColorMode::parse("always").unwrap(), ColorMode::Always);
        assert_eq!(ColorMode::parse("never").unwrap(), ColorMode::Never);
    }

    #[test]
    fn invalid_color_is_structured_error() {
        let err = ColorMode::parse("sometimes").unwrap_err();

        assert_eq!(err.kind(), &ErrorKind::InvalidColor);
        assert_eq!(err.message(), "invalid color mode: sometimes");
        assert_eq!(err.suggestion(), Some("use auto, always, or never"));
    }

    #[test]
    fn no_color_only_disables_auto_mode() {
        assert!(!ColorMode::Auto.enabled(true, true));
        assert!(ColorMode::Always.enabled(true, false));
        assert!(!ColorMode::Never.enabled(false, true));
    }

    #[test]
    fn settings_keep_quiet_out_of_output_style() {
        let settings = CliSettings::from_flags(CliFlagValues {
            colors: "always",
            no_emoji: true,
            quiet: true,
        })
        .unwrap();

        assert_eq!(settings.config.color_mode(), ColorMode::Always);
        assert_eq!(settings.config.emoji_mode(), EmojiMode::Disabled);
        assert!(settings.quiet);

        let style = settings.config.output_style(false, false);
        assert!(style.colors);
        assert!(!style.emoji);
    }
}
