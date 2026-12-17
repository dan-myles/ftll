//! The machine registry: every satellite the commander has known, folded from the `machine.*`
//! events in its log into the `machines` table, in the same transaction as the events.
//!
//! Load is the exception: heartbeats change it every few seconds, so it lives only in memory
//! ([`Registry::set_load`]) and is never logged. Status is online while a satellite's link is up.

use std::collections::BTreeMap;

use ftll_protocol::machine::{Event, Load, Machine, MachineStatus, Registration};
use ftll_protocol::{MachineId, Millis};
use rusqlite::params;

use crate::Result;

#[derive(Debug, Clone, Default)]
pub struct Registry {
    machines: BTreeMap<MachineId, Machine>,
}

impl Registry {
    /// The registry as stored.
    pub fn load(conn: &rusqlite::Connection) -> Result<Self> {
        let mut statement = conn.prepare("SELECT json FROM machines")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut machines = BTreeMap::new();
        for row in rows {
            let machine: Machine = serde_json::from_str(&row?)?;
            machines.insert(machine.id.clone(), machine);
        }
        Ok(Self { machines })
    }

    pub fn get(&self, id: &MachineId) -> Option<&Machine> {
        self.machines.get(id)
    }

    /// Every machine, by id.
    pub fn machines(&self) -> Vec<Machine> {
        self.machines.values().cloned().collect()
    }

    pub fn online(&self) -> impl Iterator<Item = &Machine> {
        self.machines
            .values()
            .filter(|machine| machine.status == MachineStatus::Online)
    }

    /// What `registration` from a link whose `Hello` named `name` records: the whole machine
    /// when it is new or anything about it changed, else that it is back online.
    pub fn register(&self, registration: Registration, name: String, now: Millis) -> Event {
        let Registration {
            machine,
            log,
            os,
            arch,
            software,
            load,
            // Fleet UI: health is the fleet's to keep, never the log's.
            backend: _,
            // Build hosts and device mirrors (F1): so are labels.
            labels: _,
            // Fleet roles (F1): applied as settings before this, never logged.
            fleet: _,
        } = registration;
        let same = self.machines.get(&machine).is_some_and(|known| {
            known.name == name
                && known.os == os
                && known.arch == arch
                && known.software == software
                && known.log == log
        });
        if same {
            return Event::Online { machine, load };
        }
        // Fleet UI: a person's name for it outlives its registering again.
        let label = self.machines.get(&machine).and_then(|known| known.label.clone());
        Event::Registered {
            machine: Machine {
                name,
                os,
                arch,
                software,
                status: MachineStatus::Online,
                last_mirrored: None,
                last_seen: now,
                load: Some(load),
                route: None,
                label,
                // Recovery: a mirror that parted from this log stays so until re-mirrored; a new
                // log (a wiped machine) gets a mirror of its own.
                diverged: self
                    .machines
                    .get(&machine)
                    .filter(|known| known.log == log)
                    .and_then(|known| known.diverged.clone()),
                id: machine,
                log,
            },
        }
    }

    /// A heartbeat. Not logged.
    pub fn set_load(&mut self, id: &MachineId, load: Load) {
        if let Some(machine) = self.machines.get_mut(id)
            && machine.status == MachineStatus::Online
        {
            machine.load = Some(load);
        }
    }

    /// Applies `event`, appended at `at`, and writes the machine it changed to the table.
    pub fn apply(&mut self, tx: &rusqlite::Transaction<'_>, event: &Event, at: Millis) -> Result<()> {
        let id = match event {
            Event::Registered { machine } => {
                self.machines.insert(machine.id.clone(), machine.clone());
                &machine.id
            }
            Event::Online { machine, load } => {
                if let Some(known) = self.machines.get_mut(machine) {
                    known.status = MachineStatus::Online;
                    known.last_seen = at;
                    known.load = Some(*load);
                }
                machine
            }
            Event::Offline { machine, last_seen } => {
                if let Some(known) = self.machines.get_mut(machine) {
                    known.status = MachineStatus::Offline;
                    known.last_seen = *last_seen;
                    known.load = None;
                }
                machine
            }
            // Fleet UI
            Event::Renamed { machine, label } => {
                if let Some(known) = self.machines.get_mut(machine) {
                    known.label.clone_from(label);
                }
                machine
            }
            // Recovery
            Event::Diverged { machine, diverged } => {
                if let Some(known) = self.machines.get_mut(machine) {
                    known.diverged = Some(diverged.clone());
                }
                machine
            }
            Event::Remirrored { machine } => {
                if let Some(known) = self.machines.get_mut(machine) {
                    known.diverged = None;
                }
                machine
            }
        };
        if let Some(machine) = self.machines.get(id) {
            tx.execute(
                "INSERT OR REPLACE INTO machines (id, json) VALUES (?1, ?2)",
                params![id.as_str(), serde_json::to_string(machine)?],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registration(log: &str) -> Registration {
        Registration {
            machine: "studio".into(),
            log: log.into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            software: "ftll 0.1.0".into(),
            load: Load {
                running_runs: 1,
                running_threads: 1,
            },
            backend: None,
            labels: Vec::new(),
            fleet: None,
        }
    }

    #[test]
    fn a_known_machine_comes_back_online_and_a_changed_one_registers_again() {
        let mut registry = Registry::default();
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE machines (id TEXT PRIMARY KEY, json TEXT NOT NULL);")
            .unwrap();
        let tx = conn.transaction().unwrap();

        let first = registry.register(registration("log_1"), "studio".into(), 10);
        assert!(matches!(first, Event::Registered { .. }));
        registry.apply(&tx, &first, 10).unwrap();
        let offline = Event::Offline {
            machine: "studio".into(),
            last_seen: 20,
        };
        registry.apply(&tx, &offline, 21).unwrap();
        let machine = registry.get(&"studio".into()).unwrap();
        assert_eq!(
            (machine.status, machine.last_seen, machine.load),
            (MachineStatus::Offline, 20, None)
        );
        registry.set_load(
            &"studio".into(),
            Load {
                running_runs: 3,
                running_threads: 3,
            },
        );
        assert_eq!(
            registry.get(&"studio".into()).unwrap().load,
            None,
            "no load while offline"
        );

        let back = registry.register(registration("log_1"), "studio".into(), 30);
        assert_eq!(
            back,
            Event::Online {
                machine: "studio".into(),
                load: Load {
                    running_runs: 1,
                    running_threads: 1
                }
            }
        );
        registry.apply(&tx, &back, 30).unwrap();
        assert_eq!(registry.get(&"studio".into()).unwrap().last_seen, 30);

        // Wiped: same machine, new log.
        let wiped = registry.register(registration("log_2"), "studio".into(), 40);
        assert!(matches!(&wiped, Event::Registered { machine } if machine.log.as_str() == "log_2"));
        registry.apply(&tx, &wiped, 40).unwrap();
        tx.commit().unwrap();
        let stored = Registry::load(&conn).unwrap();
        assert_eq!(stored.machines(), registry.machines());
    }
}
