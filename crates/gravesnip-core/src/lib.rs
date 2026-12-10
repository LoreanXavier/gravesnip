//! Logic that does not touch Win32: protocol parsing, settings, geometry.
//! Everything here is unit tested on its own.

pub mod edit;
pub mod geometry;
pub mod handler;
pub mod legacy;
pub mod pct;
pub mod play;
pub mod recording;
pub mod settings;
pub mod setup;
pub mod update;
pub mod uri;
