//! Hardware test of the Star TSP143 port (#311): one job through the real port ([`Tsp143`], the
//! `socket` backend to `socket://HOST`), as the agent runs it, without the hub. Ours, test tooling only:
//! what goes to the printer is the port's.
//!
//! `star_print HOST PNG PAGESIZE`: the PNG must be the page's size in dots (the port says which).

use maker_connect_engine::ports::star_cups::Tsp143;
use maker_connect_engine::{Order, Port};
use maker_connect_protocol::JobOrder;
use std::sync::mpsc;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() != 3 {
        eprintln!("usage: star_print HOST PNG PAGESIZE");
        std::process::exit(2);
    }
    let file = std::path::PathBuf::from(&a[1]);
    let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let (order_tx, order_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();
    let host = a[0].clone();
    let port = std::thread::spawn(move || Box::new(Tsp143::new(&host)).run(order_rx, event_tx));
    let order = JobOrder {
        id: 1,
        name: "star_print".to_owned(),
        download: String::new(),
        size,
        from_line: None,
        tape_mm: None,
        label_length_mm: None,
        page_size: Some(a[2].clone()),
        tag_mac: None,
    };
    order_tx
        .send(Order::Job { order, file })
        .expect("send the job");
    for event in event_rx.iter() {
        println!("{event:?}");
        if matches!(event, maker_connect_engine::Event::JobEnd(_)) {
            break;
        }
    }
    let _ = order_tx.send(Order::Close);
    let _ = port.join();
}
