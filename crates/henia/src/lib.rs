//! Sync and transform agent artifacts from git repositories.
//!
//! Every external format has a wire type in `<context>::wire` that mirrors it.
//! Domain values are newtypes and sum types that exist only after a boundary
//! parser accepted a wire value or text. Workflows are pure functions over
//! domain values that return outcome sum types; filesystem, process and
//! network effects go through [`host::Host`] and the CLI.
#![deny(unsafe_code)]

pub mod artifact;
pub mod build;
pub mod component;
pub mod config;
pub mod deps;
pub mod fmt;
pub mod host;
pub mod install;
pub mod library;
pub mod lint;
pub mod name;
pub mod preload;
pub mod problem;
pub mod profile;
pub mod query;
pub mod reference;
pub mod runtime;
pub mod similarity;
pub mod slots;
pub mod template;
