//! Regression tests for destructor.
use rxui_slice::*;
use std::{sync::mpsc, time::Duration};
struct Packet(Option<Writer<Packet>>);
impl PartialEq for Packet {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}
impl Drop for Packet {
    fn drop(&mut self) {
        if let Some(w) = self.0.take() {
            w.set(Packet(None))
        }
    }
}
#[test]
fn writer_drop() {
    let v = Value::new(Packet(None));
    let w = v.writer();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        w.set(Packet(Some(w.clone())));
        tx.send(1).unwrap();
        w.set(Packet(None));
        for _ in 0..1024 {
            w.set(Packet(Some(w.clone())));
            w.set(Packet(None));
        }
        tx.send(2).unwrap();
    });
    assert_eq!(rx.recv(), Ok(1));
    assert_eq!(rx.recv_timeout(Duration::from_millis(500)), Ok(2));
}

struct Callback(Option<Box<dyn FnOnce()>>);
impl PartialEq for Callback {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}
impl Drop for Callback {
    fn drop(&mut self) {
        if let Some(callback) = self.0.take() {
            callback();
        }
    }
}

#[test]
fn replaced_objects_can_read_and_write_their_slot() {
    let value = Value::new(Callback(None));
    let v = value.clone();
    value.set(Callback(Some(Box::new(move || {
        v.with(|old| assert!(old.0.is_none()));
        v.set(Callback(None));
    }))));
    value.set(Callback(None));
    let rows = ListValue::new([]);
    let r = rows.clone();
    rows.push(Callback(Some(Box::new(move || {
        r.push(Callback(None));
    }))));
    rows.set(0, Callback(None));
    assert_eq!(rows.len(), 2);
}
