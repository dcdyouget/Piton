//! Read-only provider discovery.

use crate::Harness;
use zeron_proto::HarnessId;

pub fn installed(id: HarnessId) -> bool {
    use HarnessId::*;
    match id {
        ClaudeCode => crate::ClaudeHarness::new().installed(),
        Codex => crate::CodexHarness::new().installed(),
        Cursor => crate::CursorHarness::new().installed(),
        Opencode => crate::OpencodeHarness::new().installed(),
        Pi => crate::PiHarness::new().installed(),
        Grok => crate::AcpHarness::grok().installed(),
        Hermes => crate::AcpHarness::hermes().installed(),
        Devin => crate::AcpHarness::devin().installed(),
        Antigravity => crate::AcpHarness::antigravity().installed(),
        Muse => crate::MuseHarness::new().installed(),
        Mock => false,
        Fx => crate::AcpHarness::fx().installed(),
        Registry(agent) => crate::acp_registry::installed(agent),
    }
}
