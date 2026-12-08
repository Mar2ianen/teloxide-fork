const NATIVE_BUTTON_STYLES: &[&str] = &["danger", "success", "primary"];
const REPLY_BUTTON_STYLES: &[&str] = &["danger", "success", "primary", "default", ""];

#[derive(Clone, Copy)]
pub(crate) enum NativeKeyboardLayout {
    Inline,
    Reply,
}

impl NativeKeyboardLayout {
    pub(crate) fn styles(self) -> &'static [&'static str] {
        match self {
            Self::Inline => NATIVE_BUTTON_STYLES,
            Self::Reply => REPLY_BUTTON_STYLES,
        }
    }

    pub(crate) fn accepts_style(self, style: &str) -> bool {
        match self {
            Self::Inline => self.styles().contains(&style),
            // Preserve ordinary reply-keyboard requests accepted by the server:
            // ASCII case is ignored, and "" and "default" select default style.
            Self::Reply => self.styles().iter().any(|allowed| allowed.eq_ignore_ascii_case(style)),
        }
    }
}
