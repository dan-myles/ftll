//! Machines the commander rents from a provider: Boat (boat.dev) Linux VMs that join the fleet as
//! ordinary satellites (docs/BOAT.md).
//!
//! The commander owns all of it: the adapter, the key and the record. Satellites, clients and the
//! VMs never see the key; the VMs get only a pinned, verified release and a one-use pairing.
//!
//! - [`provider`]: the `MachineProvider` trait; [`boat`] implements it on Boat's REST API and
//!   [`mock`] in memory with faults.
//! - [`secret`]: the key's vault, by reference (K2's interface).
//! - [`connect`]: connect, validate, replace, disconnect.
//! - [`ledger`]: the durable intents, provider state and FTLL health kept apart, run time.
//! - [`guard`]: sizes, TTL, running machines and the monthly spend cap.
//! - [`bootstrap`]: the setup script; [`pin`]: the signed release it installs.
//! - [`drive`]: create to ready, stop, resume, drain, delete. [`reconcile`]: crash recovery.

pub mod boat;
pub mod bootstrap;
pub mod connect;
pub mod drive;
pub mod guard;
pub mod ledger;
pub mod mock;
pub mod pin;
pub mod provider;
pub mod reconcile;
pub mod secret;
