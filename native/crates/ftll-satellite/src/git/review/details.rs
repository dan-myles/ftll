//! Optional page details. Older GitHub hosts return 404 for the stacks API.
use super::{ForgeError, Gh, Path, pulls};
use ftll_protocol::git::PrState;
use serde::Deserialize;

#[derive(Deserialize)]
struct Ref {
    #[serde(rename = "ref")]
    name: String,
}
#[derive(Deserialize)]
struct Layer {
    title: Option<String>,
    base: Option<Ref>,
    number: u64,
    head: Ref,
    state: String,
    merged_at: Option<String>,
    #[serde(default)]
    draft: bool,
}
#[derive(Deserialize)]
struct Stack {
    number: u64,
    base: Ref,
    pull_requests: Vec<Layer>,
}

fn decode<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T, ForgeError> {
    serde_json::from_str(raw).map_err(|e| ForgeError::Failed(format!("Invalid GitHub response. {e}")))
}

pub(super) async fn stack(gh: &Gh, dir: &Path, pr: u64) -> Result<Option<pulls::Stack>, ForgeError> {
    #[derive(Deserialize)]
    struct Membership {
        number: u64,
    }
    let path = format!("repos/{{owner}}/{{repo}}/stacks?pull_request={pr}");
    let raw = match gh.run(Some(dir), &["api", &path]).await {
        Err(ForgeError::Failed(e)) if e.contains("HTTP 404") => return Ok(None),
        result => result?,
    };
    let memberships: Vec<Membership> = decode(&raw)?;
    let Some(first) = memberships.first() else {
        return Ok(None);
    };
    let path = format!("repos/{{owner}}/{{repo}}/stacks/{}", first.number);
    let raw = gh.run(Some(dir), &["api", &path]).await?;
    let result = read_stack(&raw, pr)?;
    if result.as_ref().is_none_or(|stack| stack.number != first.number) {
        return Err(ForgeError::Failed(
            "The stack changed. Refresh this pull request.".into(),
        ));
    }
    Ok(result)
}

pub(super) fn read_stack(raw: &str, pr: u64) -> Result<Option<pulls::Stack>, ForgeError> {
    let data: Stack = decode(raw)?;
    if data.number == 0
        || data.pull_requests.len() > 100
        || !data.pull_requests.iter().any(|p| p.number == pr)
    {
        return Err(ForgeError::Failed(
            "The stack changed. Refresh this pull request.".into(),
        ));
    }
    Ok(Some(pulls::Stack {
        number: data.number,
        base: data.base.name,
        layers: data
            .pull_requests
            .into_iter()
            .map(|l| pulls::Layer {
                number: l.number,
                title: l.title,
                base: l.base.map(|r| r.name),
                head: l.head.name,
                state: if l.merged_at.is_some() {
                    PrState::Merged
                } else if l.state == "closed" {
                    PrState::Closed
                } else if l.draft {
                    PrState::Draft
                } else {
                    PrState::Open
                },
            })
            .collect(),
    }))
}

pub(super) async fn comments(gh: &Gh, dir: &Path, pr: u64) -> Result<Vec<pulls::LineComment>, ForgeError> {
    let path =
        format!("repos/{{owner}}/{{repo}}/pulls/{pr}/comments?sort=created&direction=desc&per_page=100");
    read_comments(&gh.run(Some(dir), &["api", &path]).await?)
}

pub(super) fn read_comments(raw: &str) -> Result<Vec<pulls::LineComment>, ForgeError> {
    #[derive(Deserialize)]
    struct Comment {
        id: u64,
        user: Option<super::Login>,
        created_at: Option<String>,
        in_reply_to_id: Option<u64>,
        path: String,
        side: Option<pulls::Side>,
        line: Option<u32>,
        body: String,
    }
    let comments: Vec<Comment> = decode(raw)?;
    Ok(comments
        .into_iter()
        .take(100)
        .rev()
        .map(|c| pulls::LineComment {
            id: c.id,
            at: super::millis(c.created_at.as_deref()),
            parent: c.in_reply_to_id,
            author: super::login(c.user),
            path: c.path,
            side: c.side.unwrap_or(pulls::Side::Right),
            line: c.line,
            body: c.body,
        })
        .collect())
}
