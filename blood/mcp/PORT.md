# Agent MCP server

| Rust in ftll-mcp/src | Blood |
| --- | --- |
| registry.rs, tools/*.rs, tools/visual.md | catalog.blood holds both registries and the Baku gate. The listing data comes from protocol 156, including descriptions and input schemas. The construct parses arguments in ftll.tools. |
| lib.rs, rpc.rs | rpc.blood, http.blood. Use receive and rendered for async dispatch or provide Host for answer. |
| http.rs | http.blood binds or resumes a loopback endpoint. Provide Host, OpenSsl, network and task services for serve. |

The satellite host uses ftll.satellite.agent_tool to map session metadata to a live session before forwarding a call.
The outside transport authenticates the device before calling answer with Outside.
Each HTTP connection closes after one request. Malformed JSON gets a generic parse error.
The CLI lists the outside catalog. The satellite starts the loopback server and forwards calls through mcp_host. The CLI construct serves /mcp. Its catalog, initialization, authentication failure and ten tool reads were compared with Rust on loopback. Baku execution and provider sessions still need live verification.
