use super::resize_tests::{connect, event, handshake, rect_header};
use super::*;
use tokio::{
    io::duplex,
    time::{timeout, Duration},
};

const IO_TIMEOUT: Duration = Duration::from_secs(2);

// The closed update loop: completing an update that carried framebuffer
// rectangles re-arms the incremental full-screen request on the wire with no
// client input involved, while an update without framebuffer rectangles
// releases the slot without re-arming (the client-side polling timer covers
// that case). This is the executable proof of the noVNC/RealVNC/TigerVNC
// one-outstanding-request update loop.
#[tokio::test]
async fn a_damage_update_rearms_on_the_wire_while_an_empty_one_does_not() {
    let (stream, mut server) = duplex(4096);
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        handshake(&mut server, (80, 60)).await;
        let _ = ready_tx.send(server);
    });
    let client = connect(stream).await;
    assert!(matches!(event(&client).await, VncEvent::SetResolution(_)));
    let mut server = ready_rx.await.unwrap();

    // One damage rectangle arrives; the next incremental request must follow
    // without any client-side Refresh input.
    let mut fbu = rect_header(
        Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        0,
    );
    fbu.extend([1, 2, 3, 0]);
    server.write_all(&fbu).await.unwrap();
    let mut request = [0; 10];
    timeout(IO_TIMEOUT, server.read_exact(&mut request))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(request, [3, 1, 0, 0, 0, 0, 0, 80, 0, 60]);

    // An empty update (a server acknowledgement without damage) completes
    // the re-armed request and must not re-arm again, so an idle desktop
    // cannot spin the request loop.
    server.write_all(&[0, 0, 0, 0]).await.unwrap();
    let mut byte = [0];
    assert!(
        timeout(Duration::from_millis(100), server.read(&mut byte))
            .await
            .is_err(),
        "expected no client bytes after an empty update"
    );

    client.close().await.unwrap();
}
