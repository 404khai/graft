//! The op log's durability and sequence numbers: a record is readable from
//! another connection the moment it returns, and a second writer never makes
//! one lose or duplicate a number.
//!
//! These pin the guarantee that keeps batching the journal out of reach: any
//! change that groups records into fewer commits has to keep both tests
//! passing, which it cannot do while `record` returns before the commit.

// Fixture helpers outside #[test] fns: panicking on setup failure is the point.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use graft_core::{BackendKind, GraftId, GraftState, RootId, Timestamp};
use graft_store::delta::{Lower, LowerKind, Op, WriteKind};
use graft_store::{Journaled, RootRecord, Store};

struct NoLower;

impl Lower for NoLower {
    fn kind(&self, path: &[u8]) -> Option<LowerKind> {
        path.is_empty().then_some(LowerKind::Dir { mode: 0o755 })
    }
    fn children(&self, _: &[u8]) -> Vec<Vec<u8>> {
        Vec::new()
    }
}

fn store_at(dir: &std::path::Path) -> Store {
    let (store, _) = Store::create(
        dir,
        &RootRecord {
            id: RootId::from_bytes([7; 16]),
            path: PathBuf::from("/r"),
            first_commit: "a".repeat(40).parse().unwrap(),
            registered_at: Timestamp::from_millis(0),
        },
    )
    .unwrap();
    store
}

fn open_at(dir: &std::path::Path) -> Store {
    Store::open(dir).unwrap()
}

fn live_graft(store: &mut Store) -> GraftId {
    let g = store
        .create_graft(
            &"src".parse().unwrap(),
            &"b".repeat(40).parse().unwrap(),
            BackendKind::Fuse,
        )
        .unwrap();
    store.set_state(g.id, GraftState::Live).unwrap();
    g.id
}

/// Journals one write of `f<n>`, returning the sequence number it took.
fn write(store: &mut Store, id: GraftId, n: u32) -> u64 {
    let mut delta = store.delta(id).unwrap();
    let op = Op::Write {
        kind: WriteKind::Create,
        path: format!("f{n}").into_bytes(),
        blob: graft_store::blobs::hash_bytes(&n.to_le_bytes()),
        mode: 0o644,
    };
    let at = Timestamp::from_millis(i64::from(n));
    let changes = delta.apply(&op, at, &NoLower);
    store
        .record(
            id,
            &Journaled {
                at,
                op: &op,
                actor: None,
                changes: &changes,
                staged: &[],
                sync: false,
            },
        )
        .unwrap()
}

/// A record is in the store the moment `record` returns: another connection
/// reads it without waiting for anything else. This is the guarantee a
/// cached sequence number must not touch.
#[test]
fn a_recorded_operation_is_visible_to_another_connection_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut writer = store_at(dir.path());
    let id = live_graft(&mut writer);
    for n in 1..=3 {
        let seq = write(&mut writer, id, n);
        assert_eq!(seq, u64::from(n));
        let reader = open_at(dir.path());
        let ops = reader.op_log(id).unwrap();
        assert_eq!(
            ops.len(),
            usize::try_from(n).unwrap(),
            "a reader saw {} of {n} operations",
            ops.len()
        );
        assert_eq!(ops.last().unwrap().seq, u64::from(n));
    }
}

/// Another writer takes the number this store expects: the write is retried
/// with the sequence read back from the store, never written twice and never
/// rejected.
#[test]
fn a_second_writer_does_not_lose_an_operation() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = store_at(dir.path());
    let id = live_graft(&mut first);
    assert_eq!(write(&mut first, id, 1), 1);
    // `first` now expects sequence 2.
    let mut second = open_at(dir.path());
    assert_eq!(write(&mut second, id, 2), 2);
    // `first`'s cached number is taken: it must resync and take 3.
    assert_eq!(write(&mut first, id, 3), 3);
    assert_eq!(write(&mut first, id, 4), 4);
    let seqs: Vec<u64> = open_at(dir.path())
        .op_log(id)
        .unwrap()
        .iter()
        .map(|op| op.seq)
        .collect();
    assert_eq!(seqs, vec![1, 2, 3, 4]);
}
