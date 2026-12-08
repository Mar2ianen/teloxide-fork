/// The addressing cases shared by request validation and Outbound.
pub(crate) enum EphemeralSendMode {
    Chat,
    EmptyParameters,
    CallbackReply,
    Receiver,
}

impl EphemeralSendMode {
    pub(crate) fn from_address(address: Option<(bool, bool)>) -> Self {
        match address {
            None => Self::Chat,
            Some((false, false)) => Self::EmptyParameters,
            Some((false, true)) => Self::CallbackReply,
            Some((true, _)) => Self::Receiver,
        }
    }
}
