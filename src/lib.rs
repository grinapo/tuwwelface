//! Web interface for administrators of one tuwunel Matrix homeserver.
//!
//! The program renders HTML and is the only party that talks to the
//! homeserver's admin API, so that access tokens never reach the browser.
//! The library half exists so that tests and examples drive the same router as
//! the binary.

pub mod activity;
pub mod auth;
pub mod cache;
pub mod config;
pub mod measure;
pub mod notices;
pub mod text;
pub mod tuwunel;
pub mod view;
pub mod web;
