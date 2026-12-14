#![cfg(feature = "cache_me")]

use std::{
    io::Write,
    net::{TcpListener, TcpStream},
    sync::mpsc,
    thread,
    time::Duration,
};

mod support;

use serde_json::json;
use support::read_http_request;
use teloxide_core::{adaptors::CacheMe, prelude::*, Bot};

fn read_request(client: &mut TcpStream) -> String {
    String::from_utf8(read_http_request(client)).unwrap().to_ascii_lowercase()
}

fn write_response(client: &mut TcpStream, result: serde_json::Value) {
    let body = json!({"ok": true, "result": result}).to_string();
    write!(
        client,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: \
         close\r\n\r\n{}",
        body.len(),
        body
    )
    .unwrap();
}

fn self_info(first_name: &str) -> serde_json::Value {
    json!({
        "id": 123,
        "is_bot": true,
        "first_name": first_name,
        "can_join_groups": false,
        "can_read_all_group_messages": false,
        "supports_inline_queries": false,
        "needs_inline_query_location": false,
        "can_connect_to_business": false,
        "supports_guest_queries": false,
        "supports_join_request_queries": false,
        "has_topics_enabled": false,
        "allows_users_to_create_topics": false,
        "has_topic_sidebar": false,
        "can_manage_bots": false,
        "has_main_web_app": false
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn old_in_flight_get_me_cannot_repopulate_invalidated_cache() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    let server = thread::spawn(move || {
        let (mut old_get_me, _) = listener.accept().unwrap();
        assert!(read_request(&mut old_get_me).contains("/getme "));
        started_tx.send(()).unwrap();

        // A settings request completes while the initial getMe is still in
        // flight and must replace the shared cache generation.
        let (mut settings, _) = listener.accept().unwrap();
        assert!(read_request(&mut settings).contains("/setmysettings "));
        write_response(&mut settings, json!(true));

        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        write_response(&mut old_get_me, self_info("before-change"));

        // The old response is allowed to finish for its original caller,
        // but a subsequent getMe must fetch the post-change generation.
        let (mut fresh_get_me, _) = listener.accept().unwrap();
        assert!(read_request(&mut fresh_get_me).contains("/getme "));
        write_response(&mut fresh_get_me, self_info("after-change"));
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let cloned = cached.clone();
    let old_request = tokio::spawn(async move { cloned.get_me().await.unwrap() });

    // This blocks a test worker, not the mocked HTTP server or the request
    // executor. The test runtime has two workers explicitly.
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    cached.set_my_settings().await.unwrap();
    release_tx.send(()).unwrap();

    assert_eq!(old_request.await.unwrap().user.first_name, "before-change");
    assert_eq!(cached.get_me().await.unwrap().user.first_name, "after-change");
    server.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_cold_misses_coalesce_to_one_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(false).unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (count_tx, count_rx) = mpsc::channel();

    let server = thread::spawn(move || {
        let mut get_me_count = 0_usize;
        let (mut conn, _) = listener.accept().unwrap();
        assert!(read_request(&mut conn).contains("/getme "));
        get_me_count += 1;
        started_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        write_response(&mut conn, self_info("coalesced"));
        // No second getMe connection may arrive: waiters resolve from
        // the shared generation. A short accept timeout proves absence.
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_millis(300);
        while std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut extra, _)) => {
                    let _ = read_request(&mut extra);
                    get_me_count += 1;
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("accept: {e}"),
            }
        }
        count_tx.send(get_me_count).unwrap();
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let mut handles = Vec::new();
    for _ in 0..5 {
        let cloned = cached.clone();
        handles.push(tokio::spawn(async move { cloned.get_me().await.unwrap() }));
    }

    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(handles.iter().all(|h| !h.is_finished()), "waiters must wait for the leader");

    release_tx.send(()).unwrap();
    for handle in handles {
        assert_eq!(handle.await.unwrap().user.first_name, "coalesced");
    }
    assert_eq!(count_rx.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
    server.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn leader_failure_lets_waiter_retry_as_next_leader() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    let server = thread::spawn(move || {
        // Leader connection: held, then answered with an API error.
        let (mut leader_conn, _) = listener.accept().unwrap();
        assert!(read_request(&mut leader_conn).contains("/getme "));
        started_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let body = json!({"ok": false, "error_code": 500, "description": "Internal"}).to_string();
        let _ = write!(
            leader_conn,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        // Waiter's retry becomes the next leader on a fresh connection.
        let (mut waiter_conn, _) = listener.accept().unwrap();
        assert!(read_request(&mut waiter_conn).contains("/getme "));
        write_response(&mut waiter_conn, self_info("retried"));
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let leader = {
        let cloned = cached.clone();
        tokio::spawn(async move { cloned.get_me().await })
    };
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let waiter = {
        let cloned = cached.clone();
        tokio::spawn(async move { cloned.get_me().await.unwrap() })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    release_tx.send(()).unwrap();

    assert!(leader.await.unwrap().is_err(), "leader observes the failure");
    assert_eq!(waiter.await.unwrap().user.first_name, "retried");
    server.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn leader_cancellation_hands_leadership_to_waiter() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url: reqwest::Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    let server = thread::spawn(move || {
        let (mut leader_conn, _) = listener.accept().unwrap();
        assert!(read_request(&mut leader_conn).contains("/getme "));
        started_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // The leader was aborted; its connection may already be gone.
        let _ = write_response_inner(&mut leader_conn, self_info("abandoned"));
        let (mut waiter_conn, _) = listener.accept().unwrap();
        assert!(read_request(&mut waiter_conn).contains("/getme "));
        write_response(&mut waiter_conn, self_info("takeover"));
    });

    let cached = CacheMe::new(Bot::new("123:offline").set_api_url(url));
    let leader = {
        let cloned = cached.clone();
        tokio::spawn(async move { cloned.get_me().await })
    };
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let waiter = {
        let cloned = cached.clone();
        tokio::spawn(async move { cloned.get_me().await.unwrap() })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;

    leader.abort();
    release_tx.send(()).unwrap();

    assert_eq!(waiter.await.unwrap().user.first_name, "takeover");
    server.join().unwrap();
}

fn write_response_inner(client: &mut TcpStream, result: serde_json::Value) -> std::io::Result<()> {
    let body = json!({"ok": true, "result": result}).to_string();
    write!(
        client,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: \
         close\r\n\r\n{}",
        body.len(),
        body
    )
}
