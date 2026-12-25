// Hermes v1.1.1 commit 4f19896848cf7d09d934ec99c12f1c2e6c7de6ec contract sha256 98c98f955ceb975b565c24d43e5f778f5c092a4e6f96000574e13d3d48027bdc
#![allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub enum ServerRequest {
    Approval(crate::schemas::ApprovalRequestParams),
    Clarify(crate::schemas::ClarifyRequestParams),
    DeviceAuthorize(crate::schemas::DeviceAuthorizeRequestParams),
    DeviceCancel(crate::schemas::DeviceCancelRequestParams),
    DeviceExec(crate::schemas::DeviceExecRequestParams),
    DeviceRelease(crate::schemas::DeviceReleaseRequestParams),
    DisplayInstallSudo(crate::schemas::DisplayInstallSudoParams),
    PluginRequest(crate::schemas::PluginRequestParams),
    PreviewAct(crate::schemas::PreviewActRequestParams),
    PreviewRead(crate::schemas::ReadRangeRequestParams),
    Secret(crate::schemas::SecretRequestParams),
    SetupBeat(crate::schemas::SetupBeatRequestParams),
    Sudo(crate::schemas::SudoRequestParams),
    TerminalRead(crate::schemas::ReadRangeRequestParams),
    ThemeApply(crate::schemas::ThemeApplyRequestParams),
    ThemePick(crate::schemas::ThemePickRequestParams),
    Tour(crate::schemas::TourRequestParams),
    VaultCode(crate::schemas::VaultCodeRequestParams),
    VaultSaveLogin(crate::schemas::VaultSaveLoginRequestParams),
    VaultUnlockPrompt(crate::schemas::VaultUnlockRequestParams),
    WindowRead(crate::schemas::EmptyRequestParams),
    Unknown(serde_json::Value),
}
pub const REQUIRED_FIELDS: &[(&str, &[&str])] = &[
    ("approval", &["request_id", "session_id"]),
    ("clarify", &["questions", "session_id"]),
    (
        "device.authorize",
        &["device_id", "session_id", "summary", "tool"],
    ),
    ("device.cancel", &["device_id", "exec_id", "session_id"]),
    (
        "device.exec",
        &["command", "device_id", "exec_id", "grant", "session_id"],
    ),
    ("device.release", &["device_id", "grant", "session_id"]),
    ("display.install.sudo", &["profile_key", "session_id"]),
    ("plugin.request", &["name", "plugin", "session_id"]),
    ("preview.act", &["action", "session_id"]),
    ("preview.read", &["session_id"]),
    ("secret", &["env_var", "prompt", "session_id"]),
    ("setup_beat", &["beat", "card", "session_id"]),
    ("sudo", &["session_id"]),
    ("terminal.read", &["session_id"]),
    ("theme.apply", &["session_id"]),
    ("theme.pick", &["picker", "session_id"]),
    ("tour", &["action", "session_id"]),
    ("vault.code", &["session_id"]),
    ("vault.save_login", &["origin", "session_id", "site"]),
    (
        "vault.unlock_prompt",
        &["backend", "display_name", "session_id"],
    ),
    ("window.read", &["session_id"]),
];
pub mod approval {
    pub const NAME: &str = "approval";
    pub type Params = crate::schemas::ApprovalRequestParams;
    pub type Result = crate::schemas::ApprovalResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod clarify {
    pub const NAME: &str = "clarify";
    pub type Params = crate::schemas::ClarifyRequestParams;
    pub type Result = crate::schemas::ClarifyResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod device_authorize {
    pub const NAME: &str = "device.authorize";
    pub type Params = crate::schemas::DeviceAuthorizeRequestParams;
    pub type Result = crate::schemas::DeviceAuthorizeResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod device_cancel {
    pub const NAME: &str = "device.cancel";
    pub type Params = crate::schemas::DeviceCancelRequestParams;
    pub type Result = crate::schemas::DeviceCancelResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod device_exec {
    pub const NAME: &str = "device.exec";
    pub type Params = crate::schemas::DeviceExecRequestParams;
    pub type Result = crate::schemas::DeviceExecResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod device_release {
    pub const NAME: &str = "device.release";
    pub type Params = crate::schemas::DeviceReleaseRequestParams;
    pub type Result = crate::schemas::DeviceReleaseResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod display_install_sudo {
    pub const NAME: &str = "display.install.sudo";
    pub type Params = crate::schemas::DisplayInstallSudoParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod plugin_request {
    pub const NAME: &str = "plugin.request";
    pub type Params = crate::schemas::PluginRequestParams;
    pub type Result = crate::schemas::PluginRequestResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod preview_act {
    pub const NAME: &str = "preview.act";
    pub type Params = crate::schemas::PreviewActRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod preview_read {
    pub const NAME: &str = "preview.read";
    pub type Params = crate::schemas::ReadRangeRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod secret {
    pub const NAME: &str = "secret";
    pub type Params = crate::schemas::SecretRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod setup_beat {
    pub const NAME: &str = "setup_beat";
    pub type Params = crate::schemas::SetupBeatRequestParams;
    pub type Result = crate::schemas::SetupBeatResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod sudo {
    pub const NAME: &str = "sudo";
    pub type Params = crate::schemas::SudoRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod terminal_read {
    pub const NAME: &str = "terminal.read";
    pub type Params = crate::schemas::ReadRangeRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod theme_apply {
    pub const NAME: &str = "theme.apply";
    pub type Params = crate::schemas::ThemeApplyRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod theme_pick {
    pub const NAME: &str = "theme.pick";
    pub type Params = crate::schemas::ThemePickRequestParams;
    pub type Result = crate::schemas::ThemePickResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod tour {
    pub const NAME: &str = "tour";
    pub type Params = crate::schemas::TourRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod vault_code {
    pub const NAME: &str = "vault.code";
    pub type Params = crate::schemas::VaultCodeRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod vault_save_login {
    pub const NAME: &str = "vault.save_login";
    pub type Params = crate::schemas::VaultSaveLoginRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod vault_unlock_prompt {
    pub const NAME: &str = "vault.unlock_prompt";
    pub type Params = crate::schemas::VaultUnlockRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
pub mod window_read {
    pub const NAME: &str = "window.read";
    pub type Params = crate::schemas::EmptyRequestParams;
    pub type Result = crate::schemas::ValueResult;
    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = Result;
    }
}
