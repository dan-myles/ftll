//! The satellite parses GitHub records and writes review guides. It never
//! receives a token or supplies an endpoint, and this link has no write action.

use std::path::Path;
use std::sync::Arc;

use ftll_backend::Backend;
use ftll_link::{Link, LinkError};
use ftll_protocol::machine::Uplink;
use ftll_protocol::pulls::{self, Filter};
use ftll_protocol::repos::{ReviewData, ReviewRead};
use ftll_protocol::{ErrorCode, ProjectId, RpcError};

use super::super::forge::{self, Forge};
use super::{details, forge_error, internal, not_found};
use crate::orchestrator::Orchestrator;

pub(super) enum Source {
    GitHub {
        project: ProjectId,
        link: Link,
    },
    Local {
        forge: Arc<dyn Forge>,
        login: Option<String>,
    },
}

fn unexpected() -> RpcError {
    RpcError::new(
        ErrorCode::Conflict,
        "The Construct did not return the requested review.",
    )
}
fn failed(error: LinkError) -> RpcError {
    match error {
        LinkError::Remote(error) => error,
        error => RpcError::new(ErrorCode::Unreachable, error.to_string()),
    }
}

impl<B: Backend> Orchestrator<B> {
    pub(super) async fn review_source(&self, project: &ProjectId, dir: &Path) -> Result<Source, RpcError> {
        let id = project.clone();
        let found = self
            .read(move |store| store.project(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found("that project"))?;
        if found.repo.as_ref().is_some_and(|k| k.parts().0 == "github.com") {
            return Ok(Source::GitHub {
                project: project.clone(),
                link: self.git.construct_link()?,
            });
        }
        let forge = self.git.local_forge(dir).await?;
        let login = match forge.status().await {
            ftll_protocol::git::Forge::Ready { login } => login,
            other => {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    other.why().unwrap_or("Pull requests aren't available here."),
                ));
            }
        };
        Ok(Source::Local { forge, login })
    }
}

impl Source {
    async fn read(&self, read: ReviewRead) -> Result<ReviewData, RpcError> {
        let Self::GitHub { project, link } = self else {
            return Err(unexpected());
        };
        let ask = Uplink::RepoReviewRead {
            project: project.clone(),
            read,
        };
        link.request_within(&ask, forge::DEADLINE).await.map_err(failed)
    }

    pub(super) async fn list(
        &self,
        dir: &Path,
        filter: Filter,
        query: String,
        limit: u32,
    ) -> Result<pulls::Reply, RpcError> {
        if let Self::Local { forge, login } = self {
            let rows = forge
                .list(dir, filter, &query, limit)
                .await
                .map_err(forge_error)?;
            return Ok(pulls::Reply::List {
                rows,
                me: login.clone(),
            });
        }
        let ReviewData::List { login, rows } = self.read(ReviewRead::List { filter, query, limit }).await?
        else {
            return Err(unexpected());
        };
        Ok(pulls::Reply::List {
            rows: super::rows(&rows).map_err(forge_error)?,
            me: login,
        })
    }

    pub(super) async fn page(&self, dir: &Path, number: u64) -> Result<pulls::View, RpcError> {
        if let Self::Local { forge, login } = self {
            let (mut view, _) = forge.page(dir, number).await.map_err(forge_error)?;
            view.me = login.clone();
            return Ok(view);
        }
        let ReviewData::Page {
            login,
            view,
            stack,
            inline,
            notes,
        } = self.read(ReviewRead::Page { number }).await?
        else {
            return Err(unexpected());
        };
        let (mut view, _) = super::page_of(&view).map_err(forge_error)?;
        view.me = login;
        view.notes = notes;
        if let Some(stack) = stack {
            match details::read_stack(&stack, number) {
                Ok(stack) => view.stack = stack,
                Err(error) => view.notes.push(format!("Couldn’t load the stack. {error}")),
            }
        }
        if let Some(inline) = inline {
            match details::read_comments(&inline) {
                Ok(comments) => {
                    if comments.len() == 100 {
                        view.notes.push("Showing the latest 100 line comments.".into());
                    }
                    view.inline = comments;
                }
                Err(error) => view.notes.push(format!("Couldn’t load line comments. {error}")),
            }
        }
        Ok(view)
    }

    pub(super) async fn diff(&self, dir: &Path, number: u64) -> Result<(String, bool), RpcError> {
        if let Self::Local { forge, .. } = self {
            return forge.diff(dir, number).await.map_err(forge_error);
        }
        let ReviewData::Diff { text } = self.read(ReviewRead::Diff { number }).await? else {
            return Err(unexpected());
        };
        Ok((text, false))
    }

    pub(super) async fn verify(&self, dir: &Path, number: u64, head: &str) -> Result<(), RpcError> {
        if let Self::Local { forge, .. } = self {
            return super::verify_head(forge.as_ref(), dir, number, head).await;
        }
        match self.read(ReviewRead::Head { number }).await? {
            ReviewData::Head { oid } if oid == head => Ok(()),
            _ => Err(RpcError::new(
                ErrorCode::Conflict,
                "The pull request changed. Refresh it before reviewing the diff.",
            )),
        }
    }
}
