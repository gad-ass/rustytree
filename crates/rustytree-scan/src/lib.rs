//! RustyTree's scanner: where the space of a folder or a drive goes.
//!
//! - [`Scan`] runs a scan in the background; [`Tree`] can be read while it grows, and [`Scan::cancel`] stops it at any time.
//! - [`walk`] lists folders in parallel (no administrator rights); [`mft`] reads an NTFS volume's file table (administrator rights).
//!   Both fill the same tree through [`Tree::add_listing`], so what they count is one set of rules:
//!   a file with several names (hard links) counts once, links and junctions are shown but never followed, and a folder that could
//!   not be read is marked and counted.
//! - [`Filter`] says which files are asked for. [`Tree::totals_of`] counts only those, and whatever is given these totals shows only them.
//! - [`frames`] says which numbered files belong together, and [`piles`] shows them as one thing in the map and the lists.
//! - [`map`] lays the tree out as a treemap many levels deep, only what is big enough to be seen.
//! - [`stats`] has the largest files and the file types.
//! - [`dupes`] finds files with the same content; [`parts`] says which of them programs need.
//! - [`saved`] keeps a finished scan in a file; [`changes`] says what grew, shrank, came and went since.
//! - [`watch`] says that something changed since; [`same`] finds an entry again in a new scan.

pub mod changes;
pub mod dupes;
mod filter;
pub mod frames;
pub mod kind;
pub mod map;
pub mod mft;
pub mod parts;
pub mod piles;
pub mod same;
pub mod saved;
mod scan;
mod seg;
pub mod stats;
#[doc(hidden)]
pub mod synth;
mod sys;
pub use sys::{is_link_tag, unix};
mod tree;
pub mod versions;
pub mod walk;
pub mod watch;

pub use filter::Filter;
pub use kind::Kind;
pub use scan::{Method, Options, Outcome, Scan};
pub use tree::{FileId, Metric, NodeId, State, Total, Totals, Tree};
