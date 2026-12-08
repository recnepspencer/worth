mod cost;
mod downloads;
mod multipart;
mod uploads;

use std::time::Duration;

use http::{header, Request};
use tokio::net::TcpStream;
use worth_http::facade::HttpListener;

use crate::{
    wire::{Body, Client, Protocol, PEER},
    world::Server,
};

async fn listen(server: &Server) -> HttpListener {
    server
        .listen(std::net::SocketAddr::new(PEER.ip(), 0))
        .await
        .unwrap()
}

async fn connect(listener: &HttpListener, protocol: Protocol) -> Client {
    Client::handshake(
        TcpStream::connect(listener.local_addr()).await.unwrap(),
        protocol,
    )
    .await
    .unwrap()
}

async fn settled(server: &Server) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while server.handle().in_flight() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

fn content_type(request: &mut Request<Body>) {
    request.headers_mut().insert(
        header::CONTENT_TYPE,
        "multipart/form-data; boundary=worth-court".parse().unwrap(),
    );
}
