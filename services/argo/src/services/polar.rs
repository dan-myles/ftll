//! Polar, pinned to API version 2026-10, and this environment's product ids.
//!
//! Only the calls Argo makes, typed as far as Argo reads them. Product ids
//! differ between Polar's sandbox and production, so they come from
//! configuration. Requests time out after ten seconds.
//!
//! Stages that share a Polar sandbox tag their customers: each email Argo
//! sends gains the stage as a `+` suffix, and new customers carry it as
//! `metadata.stage`. Polar keeps emails unique, so the same person signing in
//! to two stages becomes two customers instead of a conflict.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::{Method, StatusCode};
use reqwest_middleware::RequestBuilder;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use crate::config::Env;
use crate::services::outbound::{self, Http};

const VERSION: &str = "2026-10";

#[derive(Clone)]
pub struct Polar(Arc<Inner>);

pub struct Inner {
    http: outbound::Client,
    base: Url,
    token: String,
    starter: String,
    pro: String,
    tag: Option<String>,
}

/// Why a Polar call failed, for the callers that handle a failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Polar has no such resource.
    #[error("Polar found no such resource")]
    NotFound,
    /// Polar rejected the request body, naming each field it refused.
    #[error("Polar rejected the request: {}", reasons(.0))]
    Rejected(Vec<Rejection>),
    /// Anything else: transport, timeouts, other statuses.
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

#[derive(Debug, Clone)]
pub struct Rejection {
    /// The body field, such as `email`.
    pub field: Option<String>,
    /// `email: value is not a valid email address`.
    pub reason: String,
}

/// Every rejection's reason, as one sentence for a log.
pub fn reasons(rejections: &[Rejection]) -> String {
    rejections
        .iter()
        .map(|rejection| rejection.reason.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Deserialize)]
pub struct Customer {
    pub id: String,
    pub external_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CustomerState {
    #[serde(default)]
    pub granted_benefits: Vec<GrantedBenefit>,
}

#[derive(Debug, Deserialize)]
pub struct GrantedBenefit {
    pub benefit_type: String,
    #[serde(default)]
    pub properties: Value,
}

#[derive(Debug, Deserialize)]
pub struct Order {
    pub product_id: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Deserialize)]
pub struct Product {
    pub id: String,
    pub prices: Vec<Price>,
}

#[derive(Debug, Deserialize)]
pub struct Price {
    pub amount_type: String,
    #[serde(default)]
    pub is_archived: bool,
    #[serde(default)]
    pub price_amount: Option<i64>,
    #[serde(default)]
    pub price_currency: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Checkout {
    url: String,
}

#[derive(Debug, Deserialize)]
struct CustomerSession {
    customer_portal_url: String,
}

#[derive(Debug, Deserialize)]
struct Page<T> {
    items: Vec<T>,
    pagination: Pagination,
}

#[derive(Debug, Deserialize)]
struct Pagination {
    max_page: u32,
}

/// A customer's contact details, keyed by the local user id.
#[derive(Debug)]
pub struct Contact<'a> {
    pub email: &'a str,
    pub name: Option<&'a str>,
}

impl std::ops::Deref for Polar {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Polar {
    pub fn new(env: &Env, http: &Http) -> Result<Self> {
        let base = match env.polar_server.as_str() {
            "production" => "https://api.polar.sh",
            "sandbox" => "https://sandbox-api.polar.sh",
            other => bail!("POLAR_SERVER must be sandbox or production, not {other:?}"),
        };
        let http = http.client(Duration::from_secs(10));
        Ok(Self(Arc::new(Inner {
            http,
            base: Url::parse(base)?,
            token: env.polar_access_token.clone(),
            starter: env.polar_product_starter.clone(),
            pro: env.polar_product_pro.clone(),
            tag: env.polar_customer_tag.clone(),
        })))
    }

    /// The email this stage gives Polar for `email`: tagged as
    /// `name+<tag>@domain`, or `name+old-<tag>@domain` when it already has a
    /// suffix, and unchanged without a tag.
    fn address(&self, email: &str) -> String {
        let Some(tag) = &self.tag else {
            return email.to_owned();
        };
        let Some((name, domain)) = email.rsplit_once('@') else {
            return email.to_owned();
        };
        let separator = if name.contains('+') { '-' } else { '+' };
        format!("{name}{separator}{tag}@{domain}")
    }

    /// This environment's Starter product.
    pub fn starter_product(&self) -> &str {
        &self.starter
    }

    /// This environment's Pro product.
    pub fn pro_product(&self) -> &str {
        &self.pro
    }

    pub async fn product(&self, id: &str) -> Result<Product, Error> {
        self.send(self.request(Method::GET, &["v1", "products", id])?)
            .await
    }

    pub async fn customer_by_external_id(&self, external_id: &str) -> Result<Customer, Error> {
        self.send(self.request(Method::GET, &["v1", "customers", "external", external_id])?)
            .await
    }

    pub async fn customer_state_by_external_id(
        &self,
        external_id: &str,
    ) -> Result<CustomerState, Error> {
        self.send(self.request(
            Method::GET,
            &["v1", "customers", "external", external_id, "state"],
        )?)
        .await
    }

    /// The first customer with this email, if any.
    pub async fn customer_by_email(&self, email: &str) -> Result<Option<Customer>, Error> {
        let request = self
            .request(Method::GET, &["v1", "customers", ""])?
            .query(&[("email", self.address(email).as_str()), ("limit", "1")]);
        let page: Page<Customer> = self.send(request).await?;
        Ok(page.items.into_iter().next())
    }

    pub async fn create_customer(
        &self,
        external_id: &str,
        contact: &Contact<'_>,
    ) -> Result<(), Error> {
        let mut body = json!({
            "external_id": external_id,
            "email": self.address(contact.email),
            "name": contact.name,
        });
        if let Some(tag) = &self.tag {
            body["metadata"] = json!({ "stage": tag });
        }
        let _: Value = self
            .send(
                self.request(Method::POST, &["v1", "customers", ""])?
                    .json(&body),
            )
            .await?;
        Ok(())
    }

    pub async fn set_external_id(&self, id: &str, external_id: &str) -> Result<(), Error> {
        let body = json!({ "external_id": external_id });
        let _: Value = self
            .send(
                self.request(Method::PATCH, &["v1", "customers", id])?
                    .json(&body),
            )
            .await?;
        Ok(())
    }

    pub async fn update_customer_by_external_id(
        &self,
        external_id: &str,
        contact: &Contact<'_>,
    ) -> Result<(), Error> {
        let body = json!({ "email": self.address(contact.email), "name": contact.name });
        let _: Value = self
            .send(
                self.request(Method::PATCH, &["v1", "customers", "external", external_id])?
                    .json(&body),
            )
            .await?;
        Ok(())
    }

    /// Every paid order of a customer, across pages.
    pub async fn paid_orders(&self, external_customer_id: &str) -> Result<Vec<Order>, Error> {
        let mut orders = Vec::new();
        let mut page = 1;
        loop {
            let request = self.request(Method::GET, &["v1", "orders", ""])?.query(&[
                ("external_customer_id", external_customer_id),
                ("status", "paid"),
                ("limit", "100"),
                ("page", &page.to_string()),
            ]);
            let result: Page<Order> = self.send(request).await?;
            orders.extend(result.items);
            if page >= result.pagination.max_page {
                return Ok(orders);
            }
            page += 1;
        }
    }

    /// A hosted checkout URL for `product_id`, owned by an existing customer.
    pub async fn create_checkout(
        &self,
        product_id: &str,
        customer_id: &str,
        success_url: &str,
    ) -> Result<String, Error> {
        let body = json!({
            "products": [product_id],
            "customer_id": customer_id,
            "success_url": success_url,
            "allow_discount_codes": true,
        });
        let checkout: Checkout = self
            .send(
                self.request(Method::POST, &["v1", "checkouts", ""])?
                    .json(&body),
            )
            .await?;
        Ok(checkout.url)
    }

    /// A customer portal URL that returns to `return_url`.
    pub async fn create_portal_session(
        &self,
        external_customer_id: &str,
        return_url: &str,
    ) -> Result<String, Error> {
        let body =
            json!({ "external_customer_id": external_customer_id, "return_url": return_url });
        let session: CustomerSession = self
            .send(
                self.request(Method::POST, &["v1", "customer-sessions", ""])?
                    .json(&body),
            )
            .await?;
        Ok(session.customer_portal_url)
    }

    fn request(&self, method: Method, segments: &[&str]) -> Result<RequestBuilder> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|()| anyhow::anyhow!("Polar base URL cannot hold a path"))?
            .pop_if_empty()
            .extend(segments);
        Ok(self
            .http
            .request(method, url)
            .bearer_auth(&self.token)
            .header("Polar-Version", VERSION))
    }

    async fn send<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, Error> {
        let response = request.send().await.context("Polar did not answer")?;
        let status = response.status();
        if status.is_success() {
            return Ok(response
                .json()
                .await
                .context("Polar answered with an unexpected body")?);
        }
        if status == StatusCode::NOT_FOUND {
            return Err(Error::NotFound);
        }

        let body = response.text().await.unwrap_or_default();
        if status == StatusCode::UNPROCESSABLE_ENTITY
            && let Ok(validation) = serde_json::from_str::<Validation>(&body)
        {
            return Err(Error::Rejected(validation.rejections()));
        }
        Err(Error::Other(anyhow::anyhow!(
            "Polar answered {status}: {}",
            body.chars().take(500).collect::<String>()
        )))
    }
}

/// Polar's `HTTPValidationError`.
#[derive(Deserialize)]
struct Validation {
    #[serde(default)]
    detail: Vec<Detail>,
}

#[derive(Deserialize)]
struct Detail {
    #[serde(default)]
    loc: Vec<Value>,
    msg: String,
}

impl Validation {
    fn rejections(self) -> Vec<Rejection> {
        self.detail
            .into_iter()
            .map(|detail| {
                let field = detail.loc.last().map(|last| match last {
                    Value::String(field) => field.clone(),
                    other => other.to_string(),
                });
                let reason = format!(
                    "{}: {}",
                    field.as_deref().unwrap_or("undefined"),
                    detail.msg
                );
                Rejection { field, reason }
            })
            .collect()
    }
}
