use std::sync::Mutex;

use super::*;

#[test]
fn writes_take_all_or_nothing_and_low_water_asks_once_per_write() {
    let lows = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&lows);
    let (s, _r) = AudioStream::open(100, None, Box::new(move |ms| seen.lock().unwrap().push(ms)));
    let p20 = vec![0xfc, 1];
    let p60 = vec![0x18, 1];
    assert_eq!(s.write(vec![p20.clone(); 10]), Ok(200));
    assert_eq!(s.write(vec![p60.clone(); 10]), Ok(800));
    // 2.3 s more would pass 3 s: refused whole, nothing queued.
    assert_eq!(s.write(vec![p60.clone(); 40]), Err(("BUSY", Some(200))));
    assert_eq!(s.buffered_ms(), 800);
    assert_eq!(s.write(vec![vec![]]), Err(("BAD_REQUEST", None)));
    let mut feed = Feed {
        rx: s.rx.clone(),
        shared: Arc::clone(&s.shared),
    };
    for _ in 0..19 {
        feed.next().unwrap();
    }
    // Below 100 ms once: one audio-low, then none until the next write.
    assert_eq!(*lows.lock().unwrap(), [60]);
    assert_eq!(feed.next(), Some(p60.clone()));
    assert_eq!(feed.next(), Some(SILENCE.to_vec()));
    assert_eq!(lows.lock().unwrap().len(), 1);
    s.write(vec![p20.clone()]).unwrap();
    s.clear();
    assert_eq!(s.buffered_ms(), 0);
    assert_eq!(feed.next(), Some(SILENCE.to_vec()));
}

#[test]
fn closing_drains_or_stops() {
    let (mut s, _r) = AudioStream::open(200, None, Box::new(|_| {}));
    s.write(vec![vec![0xfc, 1]; 2]).unwrap();
    let mut feed = Feed {
        rx: s.rx.clone(),
        shared: Arc::clone(&s.shared),
    };
    s.close(true);
    assert!(feed.next().is_some() && feed.next().is_some());
    assert_eq!(feed.next(), None);
    let (mut s, _r) = AudioStream::open(200, None, Box::new(|_| {}));
    s.write(vec![vec![0xfc, 1]; 2]).unwrap();
    s.close(false);
    assert_eq!(s.write(vec![vec![0xfc, 1]]), Err(("CONFLICT", None)));
    let mut feed = Feed {
        rx: s.rx.clone(),
        shared: Arc::clone(&s.shared),
    };
    assert_eq!(feed.next(), None);
}
