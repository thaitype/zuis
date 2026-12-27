//! A transcript of 100 MB is read with a memory that does not follow its size.
//! This is a file of its own: the peak of a process is the peak of all the
//! tests in it.

mod common;

use std::io::Write;

use common::*;
use zuis_core::Window;

/// The highest the resident memory of this process has been, in bytes.
fn peak() -> u64 {
    // SAFETY: `getrusage` only writes into the struct it is given.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
    assert_eq!(rc, 0, "getrusage");
    let max = u64::try_from(usage.ru_maxrss).expect("ru_maxrss");
    // Linux counts kilobytes, macOS counts bytes.
    if cfg!(target_os = "macos") {
        max
    } else {
        max * 1024
    }
}

#[tokio::test]
async fn a_100_mb_transcript_is_read_in_a_bounded_memory_and_not_read_again() {
    let t = Transcripts::new();
    // 100 MB of records of about a kilobyte, a fifth of them with a tool call
    // and its result.
    let mut file =
        std::io::BufWriter::new(std::fs::File::create(t.transcript_path()).expect("create"));
    let body = "w".repeat(900);
    let (mut size, mut turns, mut n) = (0_u64, 0_usize, 0_u64);
    while size < 100 * 1024 * 1024 {
        let line = user(&format!("{n} {body}"));
        file.write_all(line.as_bytes()).expect("write");
        size += line.len() as u64;
        turns += 1;
        if n % 5 == 0 {
            let call = serde_json::json!({ "type": "assistant", "message": { "content": [
                { "type": "tool_use", "id": format!("toolu_{n}"), "name": "Read", "input": {} } ] } });
            let result = serde_json::json!({ "type": "user", "message": { "content": [
                { "type": "tool_result", "tool_use_id": format!("toolu_{n}"), "content": body } ] } });
            for record in [call, result] {
                let line = format!("{record}\n");
                file.write_all(line.as_bytes()).expect("write");
                size += line.len() as u64;
            }
            turns += 1;
        }
        n += 1;
    }
    file.flush().expect("flush");
    drop(file);
    assert!(size >= 100 * 1024 * 1024);

    let before = peak();
    // A reading of zero, or one in the wrong unit, would let the bound below
    // pass without measuring anything: a test process holds more than 1 MiB
    // and less than 64 GiB.
    assert!(
        (1 << 20..64 << 30).contains(&before),
        "the peak reads {before} bytes"
    );
    let newest = Window {
        limit: Some(5),
        offset: 0,
        since: None,
    };
    let read = t.read(newest).await.expect("read");
    let grown = peak().saturating_sub(before);
    eprintln!(
        "{} MiB, {turns} turns: the peak grew by {} KiB",
        size >> 20,
        grown >> 10
    );
    assert_eq!((read.total, read.turns.len()), (turns, 5));
    let last = format!("{} ", n - 1);
    let texts = read.turns.iter().filter_map(|t| t.text.as_deref());
    assert!(
        texts.into_iter().any(|t| t.starts_with(&last)),
        "the newest turns"
    );
    assert!(
        t.counts().bytes >= size,
        "the first pass goes over the file"
    );
    assert!(t.counts().largest <= CHUNK, "{}", t.counts().largest);
    // The file is 100 MiB; what the reader kept is the start of each turn.
    assert!(
        grown < 40 * 1024 * 1024,
        "the peak grew by {} MiB",
        grown >> 20
    );

    t.reset();
    t.read(newest).await.expect("read");
    assert_eq!(t.counts().bytes, 0, "a second request reads no old byte");
}
