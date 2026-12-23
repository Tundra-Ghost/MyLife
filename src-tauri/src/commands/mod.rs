//! Tauri commands, grouped by area. The core ones stay in `lib.rs`.
//! Each file only checks input and calls into `modules/` or `integrations/`.

pub mod chores;
pub mod google;
pub mod email;
pub mod extras;
pub mod gym;
pub mod life;
pub mod money;
pub mod vault;
