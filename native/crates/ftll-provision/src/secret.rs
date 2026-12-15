//! Where the provider key lives: K2's vault interface (`ftll-secrets`), re-exported so the rest of
//! this crate names it in one place. Ordinary state holds only a [`SecretRef`]; the value is
//! resolved for one call at a time and never logged.

pub use ftll_secrets::memory::MemoryStore;
pub use ftll_secrets::*;
