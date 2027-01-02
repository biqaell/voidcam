//! The shared contract. `Dom` is the single source of truth for a scene; `FrameScene` is one frame
//! ready to draw. The other crates talk only through the types here. Units: studs, degrees only in
//! the Luau API, Y up, forward = -Z, right-handed (same as Roblox).

mod dom;
mod frame;
mod morph;
pub use morph::*;
mod value;

pub use dom::*;
pub use frame::*;
pub use glam;
pub use value::*;

/// An error whose message is shown verbatim to the user or AI agent, so it must explain what is
/// wrong and how to fix it.
#[derive(Debug, Clone)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl Error {
    pub fn new(message: impl std::fmt::Display) -> Self {
        Self(message.to_string())
    }
}
pub type Result<T, E = Error> = std::result::Result<T, E>;
