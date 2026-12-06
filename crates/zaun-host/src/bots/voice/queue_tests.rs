use super::*;

fn e(t: &str) -> Entry {
    Entry {
        src: Src::Url(format!("https://x/{t}")),
        title: Some(t.to_owned()),
    }
}

fn titles(q: &Queue) -> Vec<String> {
    q.titles()
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect()
}

fn played(n: Option<Next>) -> String {
    match n {
        Some(Next::Play(e)) => e.title.unwrap_or_default(),
        Some(Next::Idle { queue_ended }) => format!("idle:{queue_ended}"),
        None => "stale".to_owned(),
    }
}

#[test]
fn remove_move_shuffle_and_clear() {
    let mut q = Queue::default();
    for t in ["a", "b", "c", "d"] {
        q.push(e(t));
    }
    assert_eq!(q.remove(1).and_then(|e| e.title).as_deref(), Some("b"));
    assert!(q.remove(9).is_none());
    assert!(q.move_to(0, 99));
    assert_eq!(titles(&q), ["c", "d", "a"]);
    assert!(q.move_to(2, 0));
    assert_eq!(titles(&q), ["a", "c", "d"]);
    assert!(!q.move_to(3, 0));
    q.shuffle(|_| 0);
    assert_eq!(titles(&q), ["c", "d", "a"]);
    q.clear();
    assert!(q.titles().is_empty());
    for i in 0..QUEUE_MAX {
        assert!(q.push(e(&i.to_string())).is_some());
    }
    assert!(q.push(e("x")).is_none());
}

#[test]
fn loop_rules() {
    use TrackEndReason as R;
    let mut q = Queue::default();
    q.push(e("b"));
    q.current = Some((1, e("a")));
    // A stale id (the track was replaced) changes nothing.
    assert_eq!(played(q.ended(9, R::Finished)), "stale");
    // Off: go on, then idle with queue-ended.
    assert_eq!(played(q.ended(1, R::Finished)), "b");
    q.current = Some((2, e("b")));
    assert_eq!(played(q.ended(2, R::Skipped)), "idle:true");
    // Track: a played-out track plays again; a skipped or failed one goes on.
    q.mode = LoopMode::Track;
    q.current = Some((3, e("a")));
    assert_eq!(played(q.ended(3, R::Finished)), "a");
    q.push(e("c"));
    q.current = Some((4, e("a")));
    assert_eq!(played(q.ended(4, R::Skipped)), "c");
    // Queue: played-out and skipped tracks go to the end; failed ones are dropped.
    q.mode = LoopMode::Queue;
    q.current = Some((5, e("c")));
    assert_eq!(played(q.ended(5, R::Finished)), "c");
    q.push(e("d"));
    q.current = Some((6, e("c")));
    assert_eq!(played(q.ended(6, R::Skipped)), "d");
    assert_eq!(titles(&q), ["c"]);
    q.current = Some((7, e("d")));
    assert_eq!(played(q.ended(7, R::Failed)), "c");
    assert!(q.titles().is_empty());
    // A full queue still takes the looped track back.
    for i in 0..QUEUE_MAX {
        q.push(e(&i.to_string()));
    }
    q.current = Some((8, e("z")));
    assert_eq!(played(q.ended(8, R::Finished)), "0");
    assert_eq!(q.titles().len(), QUEUE_MAX);
    // A pushed stream is never looped.
    q.clear();
    q.current = Some((
        10,
        Entry {
            src: Src::Stream,
            title: None,
        },
    ));
    assert_eq!(played(q.ended(10, R::Finished)), "idle:true");
}
