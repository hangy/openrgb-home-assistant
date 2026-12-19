// SPDX-License-Identifier: GPL-2.0-or-later
//! Home Assistant client used by the OpenRGB plugin.
//!
//! The client owns a small background task. Public methods never perform
//! network I/O on the caller's thread, which makes the crate suitable for the
//! C ABI used by OpenRGB's device worker threads.

mod client;
mod endpoint;
mod error;
mod light;

pub use client::{HaClient, HaConfig};
pub use endpoint::HaEndpoint;
pub use error::HaError;
pub use light::{HaSnapshot, LightState};
