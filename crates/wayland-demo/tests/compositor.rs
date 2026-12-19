// SPDX-License-Identifier: GPL-3.0-or-later

//! The demo client against the real compositor, over a real socket.

use std::time::{Duration, Instant};

use idroid_compositor::Compositor;

#[test]
fn client_maps_a_window_and_gets_touches() {
    let dir = std::env::temp_dir().join(format!("idroid-wl-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("wayland-0");
    let mut comp = Compositor::new(&socket, 320, 200).unwrap();
    let s = socket.clone();
    let client = std::thread::spawn(move || {
        let stream = std::os::unix::net::UnixStream::connect(&s).unwrap();
        let conn = wayland_client::Connection::from_socket(stream).unwrap();
        wayland_demo::run_on(conn, Some(6)).map_err(|e| e.to_string())
    });
    let start = Instant::now();
    let mut touched = false;
    let mut checked_mark = false;
    while start.elapsed() < Duration::from_secs(20) && !client.is_finished() {
        comp.dispatch();
        let wins = comp.windows();
        if let Some(w) = wins.first() {
            assert_eq!(w.title, "iDroid-rs Wayland demo");
            let img = &w.layers[0].image;
            assert_eq!((img.width, img.height), (320, 200), "configured to the output's size");
            if !touched {
                comp.touch_down(w.id, 0, 100.0, 50.0);
                comp.touch_up(0);
                touched = true;
            } else {
                // A white mark where the finger went down.
                let i = ((50 * img.width + 100) * 4) as usize;
                if img.bgra[i..i + 4] == [255, 255, 255, 255] {
                    checked_mark = true;
                }
            }
        }
        comp.frame_done();
        std::thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..50 {
        comp.dispatch();
        comp.frame_done();
        std::thread::sleep(Duration::from_millis(5));
    }
    client.join().unwrap().unwrap();
    assert!(touched, "the window was mapped");
    assert!(checked_mark, "the touch reached the client and it drew the mark");
    std::fs::remove_dir_all(&dir).unwrap();
}
