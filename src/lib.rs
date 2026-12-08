//! Timetabling data, preparation, placement editing, and optional native services.
#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "sat")]
pub mod cnf;
pub mod error;
pub mod faculty_preferences;
pub mod input;
pub mod merkle;
#[cfg(feature = "sat")]
pub mod options;
pub mod preparation;
#[cfg(any(feature = "server", all(feature = "grpc", feature = "sat")))]
mod prepared_input;
pub mod print;
#[cfg(any(feature = "server", all(feature = "grpc", feature = "sat")))]
mod remote_preferences;
#[cfg(all(feature = "grpc", feature = "sat"))]
pub mod remote_solver;
#[cfg(feature = "sat")]
pub mod sat_criteria;
#[cfg(feature = "sat")]
pub mod sat_encoders;
#[cfg(feature = "sat")]
pub mod sat_prep;
#[cfg(feature = "sat")]
pub mod sat_solver;
pub mod score;
#[cfg(feature = "search")]
pub mod search;
#[cfg(feature = "server")]
pub mod server;
#[cfg(test)]
mod shared_day_off_tests;
#[cfg(any(feature = "server", all(feature = "grpc", feature = "sat")))]
mod solve_metadata;
pub mod solver;
#[cfg(feature = "legacy-fixtures")]
pub mod sqlite;
#[cfg(feature = "server")]
pub mod store;
#[cfg(feature = "grpc")]
pub mod sync;
#[cfg(feature = "grpc")]
pub mod sync_client;
#[cfg(feature = "sat")]
pub use options::{MinimumHallpasses, Search};
#[cfg(feature = "search")]
pub mod search_options;
