//! Application modules, following docs/MODULES.md.
//!
//! A module's `mod.rs` holds its public service and types; everything else in
//! the module is private. Other modules use only that public service, and
//! only as the dependency table allows:
//!
//! | Module  | Tables  | Depends on |
//! | ------- | ------- | ---------- |
//! | users   | `users` | nothing    |
//! | auth    | none    | users      |
//! | account | none    | users      |
//! | billing | none    | users      |
//! | signals | none    | nothing    |

pub mod account;
pub mod auth;
pub mod billing;
pub mod signals;
pub mod users;
