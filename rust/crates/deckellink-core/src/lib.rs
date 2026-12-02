//! DeckelLink core library (no GUI).
//!
//! Data transfer between a PC and a DECKEL FP2A with DIALOG 11. The library never
//! starts machine functions; unknown DIALOG 11 properties stay configurable and
//! are marked as unverified (see `docs/VERIFICATION_CHECKLIST.md`).
//!
//! Stability rules for this crate: no `unsafe`, no `unwrap`/`expect`/`panic`, no
//! unchecked indexing (enforced by workspace lints).
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::float_cmp)
)]

pub mod appdata;
pub mod camcraft;
pub mod clock;
pub mod commissioning;
pub mod cutting;
pub mod databackup;
pub mod diagnostics;
pub mod error;
pub mod export;
pub mod library;
pub mod machine_messages;
pub mod model;
pub mod nc;
pub mod parameters;
pub mod profile;
pub mod profilestore;
pub mod proginfo;
pub mod runtime;
pub mod scenarios;
pub mod sim;
pub mod storage;
pub mod textdiff;
pub mod tooldb;
pub mod toolmodel;
pub mod toolusage;
pub mod transfer;
pub mod transport;
pub mod troubleshoot;
