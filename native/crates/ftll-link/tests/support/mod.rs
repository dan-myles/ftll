use ftll_link::LinkConfig;
use ftll_protocol::link::Role;

pub fn commander() -> LinkConfig {
    LinkConfig::new(Role::Commander, "commander")
}
