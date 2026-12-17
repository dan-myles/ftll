//! A thread's 3D scene on a `Stage` lane (B1, docs/FLEET.md §9.4): what its agent is building in
//! Baku, frame by frame, while someone watches.
//!
//! `Request::SceneWatch { thread }` answers a [`crate::fleet::Reply::Watching`] ticket for a
//! [`crate::lane::LaneKind::Stage`] lane. Down it come [`Down`] messages, each a 4-byte
//! big-endian length, a tag byte (`S` stage, `F` frame), and for `S` the JSON of a [`Stage`], for
//! `F` a 4-byte length, the JSON of a [`FrameHead`], then the PNG. Up it go [`Up`] messages, each a
//! 4-byte length and JSON. Frames render only while a lane is open.

use serde::{Deserialize, Serialize};

/// The largest message down a stage lane: a frame's PNG with its head.
pub const MAX_DOWN: usize = 8 * 1024 * 1024;
/// The largest message up one.
pub const MAX_UP: usize = 4 * 1024;
/// The largest frame a viewer may ask for.
pub const MAX_VIEW: (u32, u32) = (1280, 720);
/// The takes a stage message carries, newest last.
pub const MAX_TAKES: usize = 200;

/// One committed edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Take {
    pub n: u32,
    /// What made it: `run`, `open`, `restore`.
    pub tool: String,
    /// What changed, in a few words.
    pub summary: String,
    pub at: crate::Millis,
}

/// Where the scene is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Stage {
    /// Basename of the file opened in Baku. New and older unnamed scenes omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub takes: Vec<Take>,
    /// What runs now: `run` (the agent's edit), `render` (the agent's render), `view` (a frame
    /// for this viewer). None when idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<String>,
    /// The Baku the scene runs on, such as `0.6.1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baku: Option<String>,
}

/// How a frame was rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// Workbench, for a drag in progress.
    Draft,
    /// EEVEE (Cycles without a GPU).
    Final,
}

/// What a frame shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameHead {
    /// The take it shows.
    pub take: u32,
    pub width: u32,
    pub height: u32,
    pub yaw: f32,
    pub pitch: f32,
    pub quality: Quality,
    /// How long Baku took, in milliseconds.
    pub render_ms: u32,
    /// The camera framed anew for this frame, because the model outgrew the framing the frames
    /// before it shared: a viewer cuts to it rather than cross-fading two framings. Absent
    /// (false) from a machine that keeps no framing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reframed: bool,
}

/// What comes down a stage lane.
#[derive(Debug, Clone, PartialEq)]
pub enum Down {
    Stage(Stage),
    Frame(FrameHead, Vec<u8>),
}

impl Down {
    /// The message as the lane carries it.
    pub fn framed(&self) -> Vec<u8> {
        let mut body = Vec::new();
        match self {
            Down::Stage(stage) => {
                body.push(b'S');
                body.extend(serde_json::to_vec(stage).unwrap_or_default());
            }
            Down::Frame(head, png) => {
                body.push(b'F');
                let json = serde_json::to_vec(head).unwrap_or_default();
                body.extend((json.len() as u32).to_be_bytes());
                body.extend(json);
                body.extend(png);
            }
        }
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend(body);
        out
    }

    /// The next whole message at the front of `buffer`, taken out of it. `Ok(None)` when more
    /// bytes are needed; an error when the stream can't be read.
    pub fn take(buffer: &mut Vec<u8>) -> Result<Option<Down>, String> {
        if buffer.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
        if len > MAX_DOWN || len == 0 {
            return Err(format!("a stage message of {len} bytes"));
        }
        if buffer.len() < 4 + len {
            return Ok(None);
        }
        let body: Vec<u8> = buffer.drain(..4 + len).skip(4).collect();
        match body[0] {
            b'S' => serde_json::from_slice(&body[1..])
                .map(|stage| Some(Down::Stage(stage)))
                .map_err(|e| e.to_string()),
            b'F' if body.len() >= 5 => {
                let head_len = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
                let rest = &body[5..];
                if head_len > rest.len() {
                    return Err("a frame's head runs past its message".into());
                }
                let head = serde_json::from_slice(&rest[..head_len]).map_err(|e| e.to_string())?;
                Ok(Some(Down::Frame(head, rest[head_len..].to_vec())))
            }
            tag => Err(format!("a stage message tagged {tag}")),
        }
    }
}

/// What a viewer sends up a stage lane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "up", rename_all = "snake_case")]
pub enum Up {
    /// The size it shows frames at, in pixels.
    View { width: u32, height: u32 },
    /// Turn the viewport camera: radians around the scene and above its middle. `done` when the
    /// drag ended, for a final frame.
    Orbit { yaw: f32, pitch: f32, done: bool },
}

impl Up {
    pub fn framed(&self) -> Vec<u8> {
        let json = serde_json::to_vec(self).unwrap_or_default();
        let mut out = (json.len() as u32).to_be_bytes().to_vec();
        out.extend(json);
        out
    }

    /// The next whole message at the front of `buffer`, as [`Down::take`].
    pub fn take(buffer: &mut Vec<u8>) -> Result<Option<Up>, String> {
        if buffer.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
        if len > MAX_UP {
            return Err(format!("a viewer message of {len} bytes"));
        }
        if buffer.len() < 4 + len {
            return Ok(None);
        }
        let body: Vec<u8> = buffer.drain(..4 + len).skip(4).collect();
        serde_json::from_slice(&body).map(Some).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_lane_cut_anywhere() {
        let legacy: Stage = serde_json::from_str(r#"{"takes":[],"busy":"run"}"#).unwrap();
        assert_eq!(legacy.name, None);
        assert!(serde_json::to_value(legacy).unwrap().get("name").is_none());
        let stage = Down::Stage(Stage {
            name: Some("Tower.blend".into()),
            takes: vec![Take {
                n: 1,
                tool: "run".into(),
                summary: "added Rock".into(),
                at: 5,
            }],
            busy: Some("run".into()),
            baku: Some("0.6.1".into()),
        });
        let frame = Down::Frame(
            FrameHead {
                take: 1,
                width: 4,
                height: 2,
                yaw: 0.5,
                pitch: 0.3,
                quality: Quality::Final,
                render_ms: 42,
                reframed: true,
            },
            vec![1, 2, 3],
        );
        let bytes = [stage.framed(), frame.framed()].concat();
        // Byte by byte, as a lane might hand them over.
        let mut buffer = Vec::new();
        let mut got = Vec::new();
        for b in bytes {
            buffer.push(b);
            while let Some(message) = Down::take(&mut buffer).unwrap() {
                got.push(message);
            }
        }
        assert_eq!(got, vec![stage, frame]);
        let mut up = Up::Orbit {
            yaw: 1.0,
            pitch: 0.2,
            done: true,
        }
        .framed();
        assert_eq!(
            Up::take(&mut up).unwrap(),
            Some(Up::Orbit {
                yaw: 1.0,
                pitch: 0.2,
                done: true
            })
        );
        let mut huge = (u32::MAX).to_be_bytes().to_vec();
        assert!(
            Down::take(&mut huge).is_err(),
            "a hostile length is refused, not awaited"
        );
    }
}
