use super::resize_tests::{event, handshake};
use super::*;
use crate::VncConnector;
use tokio::{
    io::{duplex, DuplexStream},
    time::{timeout, Duration},
};

const IO_TIMEOUT: Duration = Duration::from_secs(2);
/// The arm expiry runs two seconds after the arm; tests wait past it.
const ARM_TIMEOUT_WAIT: Duration = Duration::from_millis(2400);

fn quality_encodings(level: VncEncoding) -> Vec<VncEncoding> {
    vec![
        VncEncoding::Tight,
        VncEncoding::Jpeg,
        VncEncoding::Zrle,
        level,
    ]
}

async fn connect(stream: DuplexStream, encodings: &[VncEncoding]) -> VncClient {
    let mut connector = VncConnector::new(stream)
        .set_auth_method(async { Ok(String::new()) })
        .set_pixel_format(PixelFormat::rgba())
        .allow_shared(true);
    for &encoding in encodings {
        connector = connector.add_encoding(encoding);
    }
    timeout(IO_TIMEOUT, connector.build().unwrap().try_start())
        .await
        .unwrap()
        .unwrap()
        .finish()
        .unwrap()
}

fn set_encodings(encodings: &[VncEncoding]) -> Vec<u8> {
    let mut bytes = vec![2, 0];
    bytes.extend_from_slice(&(encodings.len() as u16).to_be_bytes());
    for &encoding in encodings {
        bytes.extend(u32::from(encoding).to_be_bytes());
    }
    bytes
}

fn update_request(rect: Rect, incremental: bool) -> Vec<u8> {
    let mut bytes = vec![3, u8::from(incremental)];
    for value in [rect.x, rect.y, rect.width, rect.height] {
        bytes.extend(value.to_be_bytes());
    }
    bytes
}

/// The arm writes: raise the hint, then request the rectangle atomically.
fn arm_bytes(base: &[VncEncoding], rect: Rect, high: VncEncoding) -> Vec<u8> {
    let mut high_list: Vec<VncEncoding> = base
        .iter()
        .copied()
        .filter(|encoding| !encoding.is_quality_level())
        .collect();
    high_list.push(high);
    let mut bytes = set_encodings(&high_list);
    bytes.extend(update_request(rect, true));
    bytes
}

/// An empty framebuffer update releases the outstanding-update slot the
/// initial handshake request occupies. The decoder consumes it asynchronously,
/// so wait briefly before the next deterministic client input.
async fn settle(server: &mut DuplexStream) {
    server.write_all(&[0, 0, 0, 0]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
}

async fn expect_silence(server: &mut DuplexStream) {
    let mut byte = [0];
    assert!(
        timeout(Duration::from_millis(50), server.read(&mut byte))
            .await
            .is_err(),
        "expected no bytes from the client"
    );
}

async fn expect_bytes(server: &mut DuplexStream, expected: &[u8]) {
    let mut bytes = vec![0; expected.len()];
    timeout(IO_TIMEOUT, server.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(bytes, expected);
}

/// Runs the server side of the handshake concurrently with the client
/// connection (the client blocks on the banner until the server writes it),
/// then hands the server stream back for the test's assertions.
async fn connected_client(encodings: &[VncEncoding]) -> (VncClient, DuplexStream) {
    let (stream, mut server) = duplex(4096);
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        handshake(&mut server, (100, 100)).await;
        let _ = ready_tx.send(server);
    });
    let client = connect(stream, encodings).await;
    assert!(matches!(event(&client).await, VncEvent::SetResolution(_)));
    let mut server = ready_rx.await.unwrap();
    settle(&mut server).await;
    (client, server)
}

#[tokio::test]
async fn spotlight_arm_raises_quality_and_the_response_restores_it() {
    let base = quality_encodings(VncEncoding::QualityLevel2);
    let (client, mut server) = connected_client(&base).await;

    let rect = Rect {
        x: 10,
        y: 20,
        width: 64,
        height: 48,
    };
    client
        .input(X11Event::SpotlightArm {
            rect,
            high_level: 9,
        })
        .await
        .unwrap();
    expect_bytes(
        &mut server,
        &arm_bytes(&base, rect, VncEncoding::QualityLevel9),
    )
    .await;

    // The armed update's response (here: an empty update) triggers the
    // restore of the base quality hint.
    server.write_all(&[0, 0, 0, 0]).await.unwrap();
    expect_bytes(&mut server, &set_encodings(&base)).await;
    client.close().await.unwrap();
}

#[tokio::test]
async fn spotlight_arm_bypasses_an_outstanding_full_request() {
    let base = quality_encodings(VncEncoding::QualityLevel2);
    let (client, mut server) = connected_client(&base).await;

    // A whole-screen refresh occupies the ordinary outstanding-update slot.
    client.input(X11Event::Refresh).await.unwrap();
    expect_bytes(
        &mut server,
        &update_request(
            Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            true,
        ),
    )
    .await;

    // The arm deliberately bypasses that gate: x11vnc-style servers only
    // answer when damage exists, so waiting for an idle slot starves the
    // spotlight.
    let rect = Rect {
        x: 4,
        y: 8,
        width: 32,
        height: 32,
    };
    client
        .input(X11Event::SpotlightArm {
            rect,
            high_level: 9,
        })
        .await
        .unwrap();
    expect_bytes(
        &mut server,
        &arm_bytes(&base, rect, VncEncoding::QualityLevel9),
    )
    .await;

    // One response ends the arm and restores the base hint.
    server.write_all(&[0, 0, 0, 0]).await.unwrap();
    expect_bytes(&mut server, &set_encodings(&base)).await;
    client.close().await.unwrap();
}

#[tokio::test]
async fn a_second_arm_is_skipped_while_one_is_active() {
    let base = quality_encodings(VncEncoding::QualityLevel2);
    let (client, mut server) = connected_client(&base).await;

    let rect = Rect {
        x: 0,
        y: 0,
        width: 32,
        height: 32,
    };
    client
        .input(X11Event::SpotlightArm {
            rect,
            high_level: 9,
        })
        .await
        .unwrap();
    expect_bytes(
        &mut server,
        &arm_bytes(&base, rect, VncEncoding::QualityLevel9),
    )
    .await;

    client
        .input(X11Event::SpotlightArm {
            rect,
            high_level: 9,
        })
        .await
        .unwrap();
    expect_silence(&mut server).await;

    // After the response ends the arm, the next one is accepted again.
    server.write_all(&[0, 0, 0, 0]).await.unwrap();
    expect_bytes(&mut server, &set_encodings(&base)).await;
    client
        .input(X11Event::SpotlightArm {
            rect,
            high_level: 9,
        })
        .await
        .unwrap();
    expect_bytes(
        &mut server,
        &arm_bytes(&base, rect, VncEncoding::QualityLevel9),
    )
    .await;
    client.close().await.unwrap();
}

#[tokio::test]
async fn spotlight_arm_skips_lossless_modes_without_a_quality_hint() {
    let (client, mut server) = connected_client(&[VncEncoding::Tight, VncEncoding::Zrle]).await;

    client
        .input(X11Event::SpotlightArm {
            rect: Rect {
                x: 0,
                y: 0,
                width: 32,
                height: 32,
            },
            high_level: 9,
        })
        .await
        .unwrap();
    expect_silence(&mut server).await;
    client.close().await.unwrap();
}

#[tokio::test]
async fn an_unanswered_arm_expires_and_restores_the_base_quality() {
    let base = quality_encodings(VncEncoding::QualityLevel2);
    let (client, mut server) = connected_client(&base).await;

    let rect = Rect {
        x: 2,
        y: 3,
        width: 16,
        height: 16,
    };
    client
        .input(X11Event::SpotlightArm {
            rect,
            high_level: 9,
        })
        .await
        .unwrap();
    expect_bytes(
        &mut server,
        &arm_bytes(&base, rect, VncEncoding::QualityLevel9),
    )
    .await;

    // No response arrives; the arm's expiry timer restores the hint itself.
    tokio::time::sleep(ARM_TIMEOUT_WAIT).await;
    expect_bytes(&mut server, &set_encodings(&base)).await;
    client.close().await.unwrap();
}
