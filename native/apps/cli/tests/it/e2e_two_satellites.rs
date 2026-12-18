#![cfg(unix)]

// BYOK (K1) on a real fleet.
#[path = "e2e_two_satellites/accounts.rs"]
pub(crate) mod accounts;
// Thread extras (U4): `/clear` and forks on a real model.
#[path = "e2e_two_satellites/extras.rs"]
mod extras;
