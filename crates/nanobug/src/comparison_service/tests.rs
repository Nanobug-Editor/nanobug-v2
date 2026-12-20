use super::*;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn ordinary_and_file_history_reuse_only_alignment_for_equal_content() {
    let cancel = Cancellation::default();
    let pair =
        |text| [Document::new(text), Document::new("old\n")].map(|doc| doc.content_snapshot());
    let first = prepare(pair("new\n"), &cancel).unwrap();
    let same = prepare(pair("new\n"), &cancel).unwrap();
    assert!(Arc::ptr_eq(&first.alignment, &same.alignment));
    assert!(!Arc::ptr_eq(&first.sources[0], &same.sources[0]));
    let edited = prepare(pair("neu\n"), &cancel).unwrap();
    assert!(!Arc::ptr_eq(&first.alignment, &edited.alignment));
    let reversed = prepare([same.sources[1].clone(), same.sources[0].clone()], &cancel).unwrap();
    assert!(!Arc::ptr_eq(&same.alignment, &reversed.alignment));
    cancel.cancel();
    assert!(prepare(pair("new\n"), &cancel).is_err());
}

#[test]
fn recency_and_byte_limits_apply_to_all_comparison_clients() {
    let store = PreviewCache::new(2, 10);
    store.insert("a", Arc::new(1), 5);
    store.insert("b", Arc::new(2), 4);
    assert_eq!(*store.get(&"a").unwrap(), 1);
    store.insert("c", Arc::new(3), 5);
    assert!(store.get(&"b").is_none());
    store.insert("huge", Arc::new(4), 11);
    assert!(store.get(&"huge").is_none());
    assert!(store.get(&"a").is_some());
    store.insert("d", Arc::new(5), 6);
    assert!(store.get(&"c").is_none() && store.get(&"a").is_none());
    store.retain(|_| false);
    assert!(store.get(&"d").is_none());
}

#[test]
fn foreground_joins_matching_background_read_and_discards_stale_queue() {
    let store = PreviewCache::new(8, 128);
    let (tx, rx) = mpsc::channel();
    let (resume, pause) = mpsc::channel();
    store.preload(vec![1, 1, 2, 3], move |key, _| {
        tx.send(*key).unwrap();
        pause.recv_timeout(Duration::from_secs(3)).unwrap();
        Some((Arc::new(*key), 1))
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
    store.focus(Some(&1));
    resume.send(()).unwrap();
    assert_eq!(*store.wait_for(&1, &Cancellation::default()).unwrap(), 1);
    assert!(rx.recv_timeout(Duration::from_secs(2)).is_err());
    assert!(store.get(&2).is_none());
}

#[test]
fn revocation_cancels_active_prefetch_without_publishing_after_return() {
    let store = PreviewCache::new(4, 128);
    let (tx, rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let (resume, pause) = mpsc::channel();
    store.preload(vec![11, 12], move |key, cancel| {
        tx.send(*key).unwrap();
        pause.recv_timeout(Duration::from_secs(2)).unwrap();
        done_tx.send(cancel.cancelled()).unwrap();
        Some((Arc::new(*key), 1))
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 11);
    store.retain(|_| false);
    resume.send(()).unwrap();
    assert!(done_rx.recv_timeout(Duration::from_secs(2)).unwrap());
    assert!(store.wait_for(&11, &Cancellation::default()).is_none());
    assert!(rx.recv_timeout(Duration::from_secs(2)).is_err());
    assert!(store.get(&11).is_none());
}
