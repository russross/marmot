//! Timetabling data, preparation, placement editing, and optional native services.
#[cfg(feature = "authorization")]
pub mod authorization;
#[cfg(feature = "sat")]
pub mod cnf;
pub mod error;
pub mod faculty_preferences;
pub mod input;
pub mod merkle;
#[cfg(feature = "sat")]
pub mod options;
pub mod preparation;
#[cfg(any(feature = "authorization", feature = "worker", feature = "reports"))]
mod prepared_input;
pub mod print;
#[cfg(feature = "authorization")]
pub mod queries;
#[cfg(feature = "authorization")]
pub mod relationships;
#[cfg(any(feature = "authorization", feature = "worker", feature = "reports"))]
mod remote_preferences;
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
#[cfg(feature = "authorization")]
mod solve_metadata;
pub mod solver;
#[cfg(feature = "worker")]
pub mod solver_worker;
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

#[cfg(feature = "protocol")]
pub mod wire {
    include!(concat!(env!("OUT_DIR"), "/marmot.sync.v1.rs"));
}

#[cfg(any(feature = "authorization", feature = "grpc"))]
mod published;
#[cfg(feature = "authorization")]
pub mod transactions;

#[cfg(feature = "reports")]
pub mod report;
