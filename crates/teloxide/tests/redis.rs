#[cfg(feature = "atomic-dialogue-storage")]
mod atomic_dialogue;
mod dialogue_contract;

use std::{
    fmt::{Debug, Display},
    sync::Arc,
};
use telorite::{
    dispatching::dialogue::{RedisStorage, RedisStorageError, Serializer, Storage},
    types::ChatId,
};

#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn test_redis_json() {
    let storage = RedisStorage::open(
        "redis://127.0.0.1:7777",
        telorite::dispatching::dialogue::serializer::Json,
    )
    .await
    .unwrap();
    test_redis(storage).await;
}

#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn test_redis_bincode() {
    let storage = RedisStorage::open(
        "redis://127.0.0.1:7778",
        telorite::dispatching::dialogue::serializer::Bincode,
    )
    .await
    .unwrap();
    test_redis(storage).await;
}

#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn test_redis_cbor() {
    let storage = RedisStorage::open(
        "redis://127.0.0.1:7779",
        telorite::dispatching::dialogue::serializer::Cbor,
    )
    .await
    .unwrap();
    test_redis(storage).await;
}

#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn redis_legacy_recovery_keeps_a_concurrent_insert() {
    use telorite::dispatching::dialogue::{serializer::Json, DialogueRecovery, ObservedDialogue};

    let url = "redis://127.0.0.1:7777";
    let reader = RedisStorage::open(url, Json).await.unwrap();
    let writer = RedisStorage::open(url, Json).await.unwrap();
    let chat = ChatId(i64::from(std::process::id()) + 10_482_900);

    let observed = Storage::<String>::observe_dialogue(reader.clone(), chat).await.unwrap();
    assert!(matches!(observed, ObservedDialogue::Absent(_)));
    writer.clone().update_dialogue(chat, "winner".to_owned()).await.unwrap();
    let recovery =
        reader.clone().recover_dialogue(chat, "default".to_owned(), observed).await.unwrap();
    assert!(matches!(recovery, DialogueRecovery::Existing(state) if state == "winner"));
    assert_eq!(
        Storage::<String>::get_dialogue(reader.clone(), chat).await.unwrap().as_deref(),
        Some("winner")
    );
    Storage::<String>::remove_dialogue(writer.clone(), chat).await.unwrap();

    let observed = Storage::<String>::observe_dialogue(reader.clone(), chat).await.unwrap();
    let recovery = reader.recover_dialogue(chat, "fresh".to_owned(), observed).await.unwrap();
    assert!(matches!(recovery, DialogueRecovery::Recovered(state) if state == "fresh"));
    Storage::<String>::remove_dialogue(writer, chat).await.unwrap();
}

#[cfg(feature = "atomic-dialogue-storage")]
#[tokio::test]
#[cfg_attr(not(CI_REDIS), ignore)]
async fn atomic_across_redis_pools_preserves_undecodable_value() {
    use deadpool_redis::redis::{AsyncCommands, Client};
    use telorite::dispatching::dialogue::{serializer::Json, AtomicInitError, Dialogue};

    let url = "redis://127.0.0.1:7777";
    let first = RedisStorage::open(url, Json).await.unwrap();
    let second = RedisStorage::open(url, Json).await.unwrap();
    // Disjoint from the other fixtures and from the two siblings below.
    let id = i64::from(std::process::id()) * 3 + 9_001_900;
    let a = Dialogue::new(first.clone(), ChatId(id));
    let b = Dialogue::new(second.clone(), ChatId(id));
    atomic_dialogue::assert_competing_insert(&a, &b).await;
    a.exit().await.unwrap();
    atomic_dialogue::assert_competing_initializers(first.clone(), second, ChatId(id + 1)).await;

    // Model a value left behind by a different serializer. Seed only if the
    // test owns this key, and compare stored bytes via a separate connection.
    let mut raw = Client::open(url).unwrap().get_multiplexed_async_connection().await.unwrap();
    let corrupt_key = id + 2;
    let bytes = b"\x00\xffnot-json";
    assert!(raw.set_nx::<_, _, bool>(corrupt_key, bytes.as_slice()).await.unwrap());
    let dialogue = Dialogue::<String, _>::new(first, ChatId(corrupt_key));
    let read = dialogue.get_or_default_atomic().await;
    let inserted = dialogue.insert_if_absent("replacement".to_owned()).await;
    let stored: Vec<u8> = raw.get(corrupt_key).await.unwrap();
    dialogue.exit().await.unwrap();

    assert!(matches!(read, Err(AtomicInitError::Storage(RedisStorageError::SerdeError(_)))));
    assert!(!inserted.unwrap());
    assert_eq!(stored, bytes);
}

type Dialogue = String;

macro_rules! test_dialogues {
    ($storage:expr, $_0:expr, $_1:expr, $_2:expr) => {
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(1)).await.unwrap(), $_0);
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(11)).await.unwrap(), $_1);
        assert_eq!(Arc::clone(&$storage).get_dialogue(ChatId(256)).await.unwrap(), $_2);
    };
}

async fn test_redis<S>(storage: Arc<RedisStorage<S>>)
where
    S: Send + Sync + Serializer<Dialogue> + 'static,
    <S as Serializer<Dialogue>>::Error: Debug + Display,
{
    test_dialogues!(storage, None, None, None);

    #[cfg(feature = "atomic-dialogue-storage")]
    {
        atomic_dialogue::assert_atomic_contract(storage.clone()).await;
        dialogue_contract::run_atomic_reference_model(storage.clone(), 77, 200).await;
        dialogue_contract::cleanup_keys(&storage).await;
    }

    Arc::clone(&storage).update_dialogue(ChatId(1), "ABC".to_owned()).await.unwrap();
    Arc::clone(&storage).update_dialogue(ChatId(11), "DEF".to_owned()).await.unwrap();
    Arc::clone(&storage).update_dialogue(ChatId(256), "GHI".to_owned()).await.unwrap();

    test_dialogues!(
        storage,
        Some("ABC".to_owned()),
        Some("DEF".to_owned()),
        Some("GHI".to_owned())
    );

    Arc::clone(&storage).remove_dialogue(ChatId(1)).await.unwrap();
    Arc::clone(&storage).remove_dialogue(ChatId(11)).await.unwrap();
    Arc::clone(&storage).remove_dialogue(ChatId(256)).await.unwrap();

    test_dialogues!(storage, None, None, None);

    // Check that a try to remove a non-existing dialogue results in an error.
    assert!(matches!(
        Arc::clone(&storage).remove_dialogue(ChatId(1)).await.unwrap_err(),
        RedisStorageError::DialogueNotFound
    ));

    // Bounded reference-model contract (#378), starting from the empty
    // state asserted above; restores emptiness afterwards.
    dialogue_contract::run_reference_model(storage.clone(), 2026, 300).await;
    dialogue_contract::cleanup_keys(&storage).await;
}

#[tokio::test]
async fn redis_remove_uses_single_del_command() {
    use std::{
        collections::HashMap,
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
    };

    use telorite::dispatching::dialogue::serializer::Json;

    // Minimal RESP fake: records every command name and answers
    // SET/GET/DEL/PING from an in-memory map, so the exact wire shape of
    // remove_dialogue is observable without a real server.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let commands: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let server = {
        let stop = Arc::clone(&stop);
        let commands = Arc::clone(&commands);
        std::thread::spawn(move || {
            let mut store: HashMap<String, Vec<u8>> = HashMap::new();
            while !stop.load(Ordering::SeqCst) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                    Err(_) => break,
                };
                stream.set_read_timeout(Some(std::time::Duration::from_millis(100))).unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    // Read one RESP array command (or time out trying).
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(_) if stop.load(Ordering::SeqCst) => break,
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => break,
                    }
                    if !line.starts_with('*') {
                        continue;
                    }
                    let argc: usize = line[1..].trim().parse().unwrap_or(0);
                    let mut args: Vec<Vec<u8>> = Vec::new();
                    for _ in 0..argc {
                        let mut len_line = String::new();
                        if reader.read_line(&mut len_line).unwrap_or(0) == 0 {
                            break;
                        }
                        let len: usize = len_line[1..].trim().parse().unwrap_or(0);
                        let mut buf = vec![0_u8; len + 2];
                        use std::io::Read as _;
                        if reader.read_exact(&mut buf).is_err() {
                            break;
                        }
                        args.push(buf[..len].to_vec());
                    }
                    if args.is_empty() {
                        continue;
                    }
                    let cmd = String::from_utf8_lossy(&args[0]).to_ascii_uppercase();
                    commands.lock().unwrap().push(cmd.clone());
                    let key = args
                        .get(1)
                        .map(|a| String::from_utf8_lossy(a).into_owned())
                        .unwrap_or_default();
                    let response: Vec<u8> = match cmd.as_str() {
                        "SET" => {
                            store.insert(key, args.get(2).cloned().unwrap_or_default());
                            b"+OK\r\n".to_vec()
                        }
                        "GET" => match store.get(&key) {
                            Some(value) => {
                                let mut r = format!("${}\r\n", value.len()).into_bytes();
                                r.extend_from_slice(value);
                                r.extend_from_slice(b"\r\n");
                                r
                            }
                            None => b"$-1\r\n".to_vec(),
                        },
                        "DEL" => {
                            let removed = if store.remove(&key).is_some() { 1 } else { 0 };
                            format!(":{removed}\r\n").into_bytes()
                        }
                        "PING" => b"+PONG\r\n".to_vec(),
                        _ => b"+OK\r\n".to_vec(),
                    };
                    if stream.write_all(&response).is_err() {
                        break;
                    }
                    let _ = stream.flush();
                }
            }
        })
    };

    let storage = RedisStorage::open(&format!("redis://127.0.0.1:{port}"), Json).await.unwrap();
    storage.clone().update_dialogue(ChatId(42), "state".to_owned()).await.unwrap();
    commands.lock().unwrap().clear();

    <RedisStorage<Json> as Storage<String>>::remove_dialogue(storage.clone(), ChatId(42))
        .await
        .unwrap();
    assert!(matches!(
        <RedisStorage<Json> as Storage<String>>::remove_dialogue(storage.clone(), ChatId(42))
            .await
            .unwrap_err(),
        RedisStorageError::DialogueNotFound
    ));

    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    let recorded = commands.lock().unwrap().clone();
    assert!(
        !recorded.iter().any(|cmd| cmd == "MULTI" || cmd == "EXEC"),
        "remove must not use a MULTI/EXEC pipeline: {recorded:?}"
    );
    // Pool checkout handshake noise (PING/CLIENT/UNWATCH) aside, each
    // remove is exactly one DEL.
    let dels: Vec<&String> = recorded.iter().filter(|cmd| cmd.as_str() == "DEL").collect();
    assert_eq!(dels, ["DEL", "DEL"], "one DEL per remove: {recorded:?}");
}
