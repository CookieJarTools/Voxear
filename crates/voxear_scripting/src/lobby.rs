//! Lobbies for C#: `Lobby` and `Lobbies` in Voxear.Networking ask through
//! the one call set here, given JSON and answered in JSON. The engine
//! answers, as it holds the lobbies (see `voxear_engine::lobby`).

use std::sync::OnceLock;

use voxear_ecs::World;

use crate::interop::{utf8, with_world};

/// What answers `Lobby` for scripts: what `what` asks (as `NativeLobby`
/// numbers them), given `text`, with the text of its answer.
pub type LobbyCall = fn(&mut World, i32, &str) -> anyhow::Result<String>;

static CALL: OnceLock<LobbyCall> = OnceLock::new();

/// Sets what answers `Lobby` in scripts; the first set is kept.
pub fn set_lobby_call(call: LobbyCall) {
    let _ = CALL.set(call);
}

/// `Lobby`: what `what` asks, given `text`; its answer written into `out`
/// when it fits, and its length. -1 where it was refused, which the
/// Console is told of, or while scripts are not running.
pub(crate) unsafe extern "C" fn lobby_call(what: i32, text: *const u8, len: i32, out: *mut u8, capacity: i32) -> i32 {
    let Some(call) = CALL.get() else { return -1 };
    let given = unsafe { utf8(text, len) };
    let bytes = match with_world(|world| Some(call(world, what, &given))) {
        Some(Ok(answer)) => answer.into_bytes(),
        Some(Err(error)) => {
            tracing::warn!(target: "script", "Lobby: {error:#}");
            return -1;
        }
        None => return -1,
    };
    if !out.is_null() && capacity >= bytes.len() as i32 {
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    }
    bytes.len() as i32
}
