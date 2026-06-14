//! Codex-derived permission/profile protocol surface.
//!
//! This crate intentionally keeps the `codex_protocol` library name and module
//! paths used by upstream Codex crates. The package is narrower than upstream
//! `codex-protocol`: it exists to preserve the permission-profile sync boundary
//! while avoiding product-layer protocol types in the AER kernel.

pub mod config_types;
pub mod error;
pub mod models;
pub mod parse_command;
pub mod permissions;
pub mod protocol;
