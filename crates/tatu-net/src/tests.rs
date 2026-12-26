//! Against a real server on this machine, with the same configuration the
//! app uses and only the time shortened.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

use super::*;

/// Stands in for the 60 s.
const SHORT: Duration = Duration::from_millis(600);
/// "At once": far below [`SHORT`] plus any retry, with room for a busy CI.
const AT_ONCE: Duration = Duration::from_millis(400);

fn short_agent() -> Agent {
    Agent::new_with_config(config(SHORT, IpFamily::Any, None))
}

/// A server that answers its only connection with `answer`, once the
/// request's headers are in.
fn serve(answer: impl FnOnce(BufReader<TcpStream>) + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut request = BufReader::new(stream);
        let mut line = String::new();
        while request.read_line(&mut line).unwrap() > 2 {
            line.clear();
        }
        answer(request);
    });
    url
}

fn head(stream: &mut TcpStream, length: usize) {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
}

/// Keeps the connection open without sending anything else.
fn go_silent(_held: impl Sized) {
    std::thread::sleep(Duration::from_secs(20));
}

#[test]
fn a_server_that_never_answers_is_cut_with_the_notice() {
    let url = serve(go_silent);
    let started = Instant::now();
    let got = fetch(&Cancel::new(), 100, get(&short_agent(), &url));
    assert_eq!(got, Err(NetError::Silent));
    assert!(started.elapsed() >= SHORT);
    assert!(started.elapsed() < SHORT * 5);
}

#[test]
fn silence_in_the_middle_of_a_download_is_cut_with_the_notice() {
    let url = serve(|mut request| {
        head(request.get_mut(), 10);
        request.get_mut().write_all(b"abc").unwrap();
        go_silent(request);
    });
    let mut arrived = Vec::new();
    let got = stream(&Cancel::new(), get(&short_agent(), &url), |chunk| {
        arrived.extend_from_slice(chunk);
        Ok::<(), NetError>(())
    });
    assert_eq!(got, Err(NetError::Silent));
    assert_eq!(arrived, b"abc");
}

#[test]
fn every_byte_starts_the_count_over() {
    // Takes three times the limit in all, but is never silent that long.
    let url = serve(|mut request| {
        let stream = request.get_mut();
        head(stream, 9);
        for _ in 0..9 {
            std::thread::sleep(SHORT / 3);
            stream.write_all(b"x").unwrap();
        }
    });
    let started = Instant::now();
    let got = fetch(&Cancel::new(), 100, get(&short_agent(), &url));
    assert_eq!(got, Ok(b"xxxxxxxxx".to_vec()));
    assert!(started.elapsed() > SHORT * 2);
}

#[test]
fn sending_has_no_limit() {
    // More than the socket buffers hold, to a server slow to take it.
    const SIZE: usize = 24 << 20;
    let url = serve(|mut request| {
        std::thread::sleep(SHORT * 2);
        io::copy(&mut request.by_ref().take(SIZE as u64), &mut io::sink()).unwrap();
        head(request.get_mut(), 2);
        request.get_mut().write_all(b"ok").unwrap();
    });
    let agent = short_agent();
    let got = fetch(&Cancel::new(), 100, move || {
        agent.post(&url).send(&vec![0u8; SIZE][..])
    });
    assert_eq!(got, Ok(b"ok".to_vec()));
}

/// Cancels after a moment; answers when it did.
fn cancel_soon(cancel: &Cancel) -> std::thread::JoinHandle<Instant> {
    let cancel = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        cancel.cancel();
        Instant::now()
    })
}

#[test]
fn cancel_answers_at_once_while_connecting() {
    let cancel = Cancel::new();
    let pressed = cancel_soon(&cancel);
    // A connection that never opens.
    let got = fetch(&cancel, 100, || {
        std::thread::sleep(Duration::from_secs(20));
        Err(HttpError::ConnectionFailed)
    });
    assert_eq!(got, Err(NetError::Cancelled));
    assert!(pressed.join().unwrap().elapsed() < AT_ONCE);
}

#[test]
fn cancel_answers_at_once_while_waiting_for_the_answer() {
    let url = serve(go_silent);
    let cancel = Cancel::new();
    let pressed = cancel_soon(&cancel);
    // The app's own client: nothing but Cancel ends this within a minute.
    let got: Result<Vec<u8>, _> = json(&cancel, get(agent(), &url));
    assert_eq!(got, Err(NetError::Cancelled));
    assert!(pressed.join().unwrap().elapsed() < AT_ONCE);
}

#[test]
fn cancel_answers_at_once_in_the_middle_of_a_download() {
    let url = serve(|mut request| {
        head(request.get_mut(), 10);
        request.get_mut().write_all(b"abc").unwrap();
        go_silent(request);
    });
    let cancel = Cancel::new();
    let pressed = cancel_soon(&cancel);
    let mut arrived = 0;
    let got = stream(&cancel, get(agent(), &url), |chunk| {
        arrived += chunk.len();
        Ok::<(), NetError>(())
    });
    assert_eq!(got, Err(NetError::Cancelled));
    assert_eq!(arrived, 3);
    assert!(pressed.join().unwrap().elapsed() < AT_ONCE);
}

#[test]
fn cancelled_before_it_starts_nothing_is_opened() {
    let cancel = Cancel::new();
    cancel.cancel();
    let got = fetch(&cancel, 100, || panic!("opened"));
    assert_eq!(got, Err(NetError::Cancelled));
}

#[test]
fn a_cancel_cuts_a_wait_short() {
    let cancel = Cancel::new();
    assert_eq!(cancel.sleep(Duration::from_millis(10)), Ok(()));
    let pressed = cancel_soon(&cancel);
    assert_eq!(
        cancel.sleep(Duration::from_secs(20)),
        Err(NetError::Cancelled)
    );
    assert!(pressed.join().unwrap().elapsed() < AT_ONCE);
}

#[test]
fn a_connection_closed_early_is_an_error_not_a_short_file() {
    let url = serve(|mut request| {
        head(request.get_mut(), 10);
        request.get_mut().write_all(b"abc").unwrap();
    });
    let got = fetch(&Cancel::new(), 100, get(&short_agent(), &url));
    assert!(matches!(got, Err(NetError::Failed(_))), "{got:?}");
}

#[test]
fn a_body_over_the_limit_is_an_error() {
    let url = serve(|mut request| {
        head(request.get_mut(), 10);
        request.get_mut().write_all(b"0123456789").unwrap();
    });
    let got = fetch(&Cancel::new(), 9, get(&short_agent(), &url));
    assert!(matches!(got, Err(NetError::Failed(_))), "{got:?}");
}

#[test]
fn json_and_status_come_through() {
    let url = serve(|mut request| {
        head(request.get_mut(), 7);
        request.get_mut().write_all(b"[1,2,3]").unwrap();
    });
    let got: Result<Vec<u32>, _> = json(&Cancel::new(), get(&short_agent(), &url));
    assert_eq!(got, Ok(vec![1, 2, 3]));

    let url = serve(|mut request| {
        write!(
            request.get_mut(),
            "HTTP/1.1 429 Slow down\r\nContent-Length: 0\r\n\r\n"
        )
        .unwrap();
    });
    let got = fetch(&Cancel::new(), 100, get(&short_agent(), &url));
    assert_eq!(got, Err(NetError::Status(429)));
}

#[test]
fn the_notices_read_the_same_whatever_was_being_done() {
    assert_eq!(
        explain("GOG request failed", NetError::Silent),
        NetError::Silent.to_string()
    );
    assert!(NetError::Silent.to_string().contains("60 segundos"));
    assert_eq!(
        explain("GOG request failed", NetError::Cancelled),
        "Descarga cancelada"
    );
    assert_eq!(
        explain("GOG request failed", HttpError::StatusCode(404)),
        "GOG request failed: http status: 404"
    );
}
