//! Who may link to the commander. The seam unit C3 fills with pairing codes, device tokens and
//! TLS: [`Admission`] is the [`Authenticator`] every accepted link goes through.
//!
//! For now the rule is **trust loopback**: a client or satellite on this machine (loopback TCP, or
//! an in-memory link) is admitted without a credential, and anything from another address is
//! refused until it can pair. No dialer is ever admitted as a commander: a fleet has one.

use std::net::SocketAddr;

use ftll_link::Authenticator;
use ftll_protocol::link::{Hello, Refusal, RefusalCode, Role};

/// Where a link comes from, as far as trust goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// In this process (`ftll up`'s satellite) or on this machine's loopback.
    Local,
    /// Another machine.
    Remote,
}

impl Origin {
    /// From a transport's peer description: an address for TCP, `memory` in process.
    pub fn of(peer: &str) -> Self {
        if peer == "memory" {
            return Origin::Local;
        }
        match peer.parse::<SocketAddr>() {
            Ok(addr) if addr.ip().is_loopback() => Origin::Local,
            _ => Origin::Remote,
        }
    }
}

/// Admits one link, given where it comes from. Its identity is the role it linked as.
#[derive(Debug, Clone, Copy)]
pub struct Admission {
    pub origin: Origin,
}

impl Authenticator for Admission {
    type Identity = Role;

    async fn admit(&self, hello: &Hello) -> Result<Role, Refusal> {
        if hello.role == Role::Commander {
            return Err(Refusal::new(
                RefusalCode::Role,
                "this is a commander, and a fleet has only one",
            ));
        }
        match self.origin {
            Origin::Local => Ok(hello.role),
            // Pairing (unit C3) admits other machines with a code or a device token.
            Origin::Remote => Err(Refusal::new(
                RefusalCode::Auth,
                "this commander only takes links from its own machine until other machines can pair",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(role: Role) -> Hello {
        Hello {
            protocol: ftll_protocol::PROTOCOL_VERSION,
            role,
            name: "x".into(),
            auth: None,
            max_frame: ftll_protocol::link::MAX_FRAME,
            software: None,
        }
    }

    #[tokio::test]
    async fn loopback_and_memory_are_trusted_and_nothing_else_is() {
        assert_eq!(Origin::of("127.0.0.1:5000"), Origin::Local);
        assert_eq!(Origin::of("[::1]:5000"), Origin::Local);
        assert_eq!(Origin::of("memory"), Origin::Local);
        assert_eq!(Origin::of("192.168.1.4:5000"), Origin::Remote);
        assert_eq!(Origin::of("stdio"), Origin::Remote);

        let local = Admission {
            origin: Origin::Local,
        };
        assert_eq!(local.admit(&hello(Role::Satellite)).await, Ok(Role::Satellite));
        assert_eq!(local.admit(&hello(Role::Client)).await, Ok(Role::Client));
        assert_eq!(
            local.admit(&hello(Role::Commander)).await.unwrap_err().code,
            RefusalCode::Role
        );
        let remote = Admission {
            origin: Origin::Remote,
        };
        assert_eq!(
            remote.admit(&hello(Role::Satellite)).await.unwrap_err().code,
            RefusalCode::Auth
        );
    }
}
