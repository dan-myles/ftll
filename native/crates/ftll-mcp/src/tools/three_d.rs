//! `3d` (the model sees `ftll_3d`, unit B1, docs/FLEET.md §9.3): 3D models through Baku, a
//! headless Blender, on the agent's own machine. One scene per thread. The satellite lists it
//! only where Baku is installed and 3D is on, and answers it itself. The caller is the thread
//! the call comes from, never an argument.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "3d";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Build, edit and render 3D models with Baku, a headless Blender 5.3, on this machine. This \
thread has one scene. `open` starts it (`width`, `height`, `fps`, or `path` to a .blend in the checkout; \
`fresh` replaces an open scene). `run` runs one Psychoscript program: bpy in JavaScript, `D` is bpy.data, `C` \
is bpy.context, operators take one object (`bpy.ops.mesh.primitive_cube_add({size: 2, location: [0, 0, 1]})`), \
`await ba.<group>.<command>({...})` calls Baku; it rolls back if it throws, and `post` can save, preview and \
log after it commits. Make one meaningful edit per `run`: the user watches the model being built live in FTLL, \
one frame per edit. `render` renders a still (`preset` workbench, eevee_fast or eevee_full, or `engine`, size, \
`samples`, `path`); read the PNG it names to look at it. `inspect` reads the scene; `snapshot` and `restore` \
(`name`, or `steps: -1`) undo exactly; `describe` gives Baku's reference (`command` such as \"script.run\", or \
`topic` such as \"bpy to JS\"). `close` saves the .blend into the checkout (`path`, default scene.blend) and \
ends the scene. Paths are relative to the checkout. Use this tool, not the `ba` CLI, so the user sees the work.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": ["open", "run", "render", "inspect", "snapshot", "restore", "describe", "close"] },
            "path": { "type": "string", "description": "open: a .blend in the checkout. render: the PNG to write. close: where to save the .blend." },
            "fresh": { "type": "boolean", "description": "open: replace this thread's open scene." },
            "width": { "type": "integer", "minimum": 4, "maximum": 8192 },
            "height": { "type": "integer", "minimum": 4, "maximum": 8192 },
            "fps": { "type": "integer", "minimum": 1, "maximum": 240 },
            "code": { "type": "string", "description": "run: the Psychoscript program." },
            "params": { "type": "object", "description": "run: JSON the program reads as `params`." },
            "post": { "type": "object", "description": "run: Baku's post steps (save, preview, log, inspect, checkpoint)." },
            "timeout_ms": { "type": "integer", "minimum": 1000, "maximum": 3600000 },
            "preset": { "type": "string", "enum": ["scene", "workbench", "eevee_fast", "eevee_full"] },
            "engine": { "type": "string", "enum": ["BLENDER_EEVEE", "BLENDER_WORKBENCH", "CYCLES"] },
            "samples": { "type": "integer", "minimum": 1, "maximum": 4096 },
            "frame": { "type": "integer" },
            "name": { "type": "string", "description": "snapshot and restore: the snapshot." },
            "steps": { "type": "integer", "description": "restore: -1 undoes the last edit." },
            "command": { "type": "string", "description": "describe: a Baku command, such as script.run." },
            "topic": { "type": "string", "description": "describe: a guide topic." },
            "options": { "type": "object", "description": "Any other parameters of Baku's command, passed as they are." },
        },
        "required": ["action"],
    })
}

pub const USAGE: &str = "Call it with `action`: `open`, `run` with `code`, `render`, `inspect`, `snapshot` or \
`restore` with `name`, `describe`, or `close`.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Open {
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        fresh: bool,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        fps: Option<u32>,
    },
    Run {
        code: String,
        #[serde(default)]
        params: Option<Value>,
        #[serde(default)]
        post: Option<Value>,
        #[serde(default)]
        timeout_ms: Option<u64>,
        #[serde(default)]
        options: Option<Value>,
    },
    Render {
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        preset: Option<String>,
        #[serde(default)]
        engine: Option<String>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        samples: Option<u32>,
        #[serde(default)]
        frame: Option<i64>,
        #[serde(default)]
        options: Option<Value>,
    },
    Inspect {
        #[serde(default)]
        options: Option<Value>,
    },
    Snapshot {
        name: String,
    },
    Restore {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        steps: Option<i64>,
    },
    Describe {
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        topic: Option<String>,
    },
    Close {
        #[serde(default)]
        path: Option<String>,
    },
}

pub fn action(arguments: &Value) -> Result<Action, crate::ToolResult> {
    super::parse(arguments, USAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_parse_as_the_description_names_them() {
        assert_eq!(
            action(&json!({ "action": "run", "code": "D.objects.length" })).unwrap(),
            Action::Run {
                code: "D.objects.length".into(),
                params: None,
                post: None,
                timeout_ms: None,
                options: None,
            }
        );
        assert!(
            action(&json!({ "action": "run" })).is_err(),
            "a run names its code"
        );
        assert_eq!(
            action(&json!({ "action": "restore", "steps": -1 })).unwrap(),
            Action::Restore {
                name: None,
                steps: Some(-1)
            }
        );
    }
}
