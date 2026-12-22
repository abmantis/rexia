//! Rexia names itself after this computer on the server until a label is chosen.
mod common;

use common::{Harness, Sessions, connect, request};
use serde_json::json;

#[test]
fn an_unlabeled_client_shows_the_hostname() {
    let Some(address) = common::server() else {
        return;
    };
    let control = connect(&address);
    let sessions = Sessions::create(&control, "rexia-client-label");
    let mut h = Harness::open(&address, &sessions.ids[0], 900., 500.);
    let id = h.wait("the connection", |m| m.client_id.clone());
    let clients = request(&control, "client.list", json!({})).unwrap();
    let labels: Vec<_> = clients["clients"]
        .as_array()
        .unwrap()
        .iter()
        // Clients of tests before this one may still be listed.
        .filter(|client| client["client_id"] == id)
        .filter_map(|client| client["info"]["label"].as_str())
        .collect();
    assert_eq!(labels, [rexia::settings::hostname()]);
}
