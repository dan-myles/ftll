use ftll_protocol::{ErrorCode, Request};
use ftll_testkit::{Client, Daemon};

#[tokio::test]
async fn a_client_may_not_follow_a_satellites_log() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let refused = client
        .request(Request::SubscribeLog {
            after: None,
            at: None,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::BadRequest);
}
