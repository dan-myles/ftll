use anyhow::{Context, anyhow};
use futures::future::try_join_all;

use crate::error::Error;
use crate::modules::billing::models::{Product, Tier};
use crate::modules::billing::{Billing, BillingFailure};
use crate::shared::list::List;

/// List each tier's current price from its Polar product.
///
/// The price is the product's active fixed price. A product without one is a
/// configuration mistake nobody can handle, so it is a defect.
#[tracing::instrument(name = "billing.products", skip_all)]
pub(crate) async fn products(billing: &Billing) -> Result<List<Product>, Error<BillingFailure>> {
    let polar = &billing.polar;

    let read = Tier::ALL.map(|tier| async move {
        let product = polar
            .product(billing.product_id(tier))
            .await
            .map_err(|error| {
                tracing::error!(error = %error, "Polar product read failed");
                Error::from(BillingFailure::ProductsUnavailable)
            })?;

        let price = product
            .prices
            .iter()
            .find(|price| price.amount_type == "fixed" && !price.is_archived);
        let (Some(amount), Some(currency)) = (
            price.and_then(|price| price.price_amount),
            price.and_then(|price| price.price_currency.clone()),
        ) else {
            return Err(Error::from(anyhow!(
                "Polar product {} has no active fixed price",
                product.id
            )));
        };

        Ok(Product {
            tier,
            amount: i32::try_from(amount).context("Polar price does not fit in i32")?,
            currency,
        })
    });

    Ok(List {
        data: try_join_all(read).await?,
        has_more: false,
    })
}
