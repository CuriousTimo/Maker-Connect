//! PrusaLink's `tests/test_keepalive.py` (`171148ce`), test by test. The queue records what is
//! enqueued and confirms it; the source patches `enqueue_instruction` and `wait_for_instruction`.
//!
//! **Not covered:** `test_singleton` (difference 1; `mc_singleton.rs` has its own tests).

use super::*;
use crate::ports::prusalink::instruction::Instruction;

type Hook = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Queue {
    sent: Mutex<Vec<(String, bool)>>,
    on_enqueue: Mutex<Option<Hook>>,
}

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        self.sent
            .lock()
            .unwrap()
            .push((instruction.message(), to_front));
        // what the real queue does before the printer's answer arrives
        instruction.sent();
        instruction.confirm(true);
        if let Some(hook) = self.on_enqueue.lock().unwrap().as_ref() {
            hook();
        }
    }
    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in instruction_list {
            self.enqueue_one(instruction, to_front);
        }
    }
}

/// The `keepalive` fixture (`:15-20`): a keepalive that is not running
fn keepalive() -> (Arc<Keepalive>, Arc<Queue>) {
    let queue = Arc::new(Queue::default());
    (Keepalive::new(queue.clone()), queue)
}

/// PrusaLink mode is the default (`:23-25`)
#[test]
fn test_default_mode() {
    let (keepalive, _) = keepalive();
    assert_eq!(keepalive.mode(), KeepaliveMode::Pl);
}

/// The mode follows Connect usage and wakes the thread (`:28-34`)
#[test]
fn test_set_use_connect() {
    let (keepalive, _) = keepalive();
    keepalive.set_use_connect(true);
    assert_eq!(keepalive.mode(), KeepaliveMode::Pc);
    assert!(keepalive.wait_evt.is_set());
    keepalive.set_use_connect(false);
    assert_eq!(keepalive.mode(), KeepaliveMode::Pl);
}

/// The M79 gcode carries the mode, it goes in front of the queue (`:44-62`)
#[test]
fn test_keepalive_sends_mode() {
    for (use_connect, mode) in [(false, "PL"), (true, "PC")] {
        let (keepalive, queue) = keepalive();
        keepalive.set_use_connect(use_connect);
        keepalive.wait_evt.clear();
        let me = Arc::downgrade(&keepalive);
        *queue.on_enqueue.lock().unwrap() = Some(Box::new(move || {
            if let Some(keepalive) = me.upgrade() {
                keepalive.stop(); // one round is enough
            }
        }));
        keepalive.keepalive().unwrap();
        assert_eq!(
            *queue.sent.lock().unwrap(),
            vec![(format!("M79 S\"{mode}\""), true)]
        );
    }
}

/// Stopping sets both events, thread is joined (`:65-72`)
#[test]
fn test_stop_and_wait() {
    let (keepalive, _) = keepalive();
    keepalive.keepalive_thread.start(|| {}).unwrap();
    keepalive.stop();
    assert!(keepalive.quit_evt.is_set());
    assert!(keepalive.wait_evt.is_set());
    keepalive.wait_stopped().unwrap();
}
