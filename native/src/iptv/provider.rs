use std::future::Future;

use super::{Channel, IptvError};

/// A provider capable of producing the live channel list of a configured source.
pub trait IptvSource {
    fn fetch_channels(&self) -> impl Future<Output = Result<Vec<Channel>, IptvError>> + Send;
}
