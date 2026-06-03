use std::io::{self, Write};

use crate::error::LnkError;

pub const SHORT_ABOUT: &str = "Dotfiles, linked. No fluff.";

pub const LONG_ABOUT: &str = "\
Lnk - Git-native dotfiles management.

Move dotfiles into a Git-managed repo, symlink them back, and keep common,
host-specific, and bootstrap workflows synced with plain Git.";

pub const COLOR_RED: &str = "\x1b[31m";
pub const COLOR_YELLOW: &str = "\x1b[33m";
pub const COLOR_CYAN: &str = "\x1b[36m";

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
}

pub fn error_message(text: impl Into<String>) -> Message {
    Message {
        text: text.into(),
        color: None,
        emoji: Some("❌"),
        bold: false,
    }
}

pub fn info(text: impl Into<String>) -> Message {
    Message {
        text: text.into(),
        color: Some(COLOR_YELLOW),
        emoji: Some("💡"),
        bold: false,
    }
}

pub fn colored(text: impl Into<String>, color: &'static str) -> Message {
    Message {
        text: text.into(),
        color: Some(color),
        emoji: None,
        bold: false,
    }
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
    use super::{COLOR_RED, OutputStyle, Writer, colored, error_message, info, render_error};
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

        writer.write(error_message("failed"));

        assert_eq!(String::from_utf8(buf).unwrap(), "❌ failed");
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
