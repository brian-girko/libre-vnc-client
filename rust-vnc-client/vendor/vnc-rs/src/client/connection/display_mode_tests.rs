use super::super::messages::{FENCE_BLOCK_BEFORE, FENCE_REQUEST, FENCE_SYNC_NEXT};
use super::resize_tests::{event, rect_header};
use super::*;
use crate::VncConnector;
use flate2::{write::ZlibEncoder, Compression};
use std::io::Write as _;
use std::time::Duration;
use tokio::io::{duplex, DuplexStream};
use tokio::time::timeout;

const IO_TIMEOUT: Duration = Duration::from_secs(2);
const OLD_ENCODINGS: &[VncEncoding] = &[VncEncoding::Tight, VncEncoding::Fence];
const NEW_ENCODINGS: &[VncEncoding] = &[VncEncoding::Zrle, VncEncoding::Fence];
const JPEG_ENCODINGS: &[VncEncoding] = &[
    VncEncoding::Tight,
    VncEncoding::Jpeg,
    VncEncoding::Zrle,
    VncEncoding::CopyRect,
    VncEncoding::Raw,
    VncEncoding::DesktopSizePseudo,
    VncEncoding::ExtendedDesktopSizePseudo,
    VncEncoding::CursorPseudo,
    VncEncoding::Fence,
    VncEncoding::QualityLevel6,
];

async fn write_bytes(server: &mut DuplexStream, bytes: &[u8]) {
    timeout(IO_TIMEOUT, server.write_all(bytes))
        .await
        .unwrap()
        .unwrap();
}

async fn read_exact(server: &mut DuplexStream, bytes: &mut [u8]) {
    timeout(IO_TIMEOUT, server.read_exact(bytes))
        .await
        .unwrap()
        .unwrap();
}

async fn read_u8(server: &mut DuplexStream) -> u8 {
    let mut byte = [0];
    read_exact(server, &mut byte).await;
    byte[0]
}

async fn read_u16(server: &mut DuplexStream) -> u16 {
    let mut bytes = [0; 2];
    read_exact(server, &mut bytes).await;
    u16::from_be_bytes(bytes)
}

async fn read_u32(server: &mut DuplexStream) -> u32 {
    let mut bytes = [0; 4];
    read_exact(server, &mut bytes).await;
    u32::from_be_bytes(bytes)
}

async fn wait_closed(server: &mut DuplexStream) {
    let mut byte = [0];
    assert_eq!(
        timeout(IO_TIMEOUT, server.read(&mut byte))
            .await
            .unwrap()
            .unwrap(),
        0
    );
}

/// Like `wait_closed`, but tolerates the closed-loop re-arm request that may
/// still be on the wire when the client closes right after a damage update.
async fn wait_closed_after_damage(server: &mut DuplexStream) {
    let mut byte = [0];
    match timeout(Duration::from_millis(500), server.read(&mut byte)).await {
        Ok(Ok(0)) => return,
        Ok(Ok(_)) => {
            // The trailing 10-byte incremental full-screen request.
            assert_eq!(byte[0], 3);
            let mut rest = [0; 9];
            timeout(IO_TIMEOUT, server.read_exact(&mut rest))
                .await
                .unwrap()
                .unwrap();
        }
        Ok(Err(error)) => panic!("read error: {error}"),
        Err(_) => {}
    }
    assert_eq!(
        timeout(IO_TIMEOUT, server.read(&mut byte))
            .await
            .unwrap()
            .unwrap(),
        0
    );
}

async fn handshake_inner(
    server: &mut DuplexStream,
    expected_encodings: &[VncEncoding],
    confirm_sync_next: bool,
) -> [u8; 16] {
    write_bytes(server, b"RFB 003.008\n").await;
    let mut version = [0; 12];
    read_exact(server, &mut version).await;
    assert_eq!(&version, b"RFB 003.008\n");

    write_bytes(server, &[1, 1]).await;
    assert_eq!(read_u8(server).await, 1);
    write_bytes(server, &0u32.to_be_bytes()).await;
    assert_eq!(read_u8(server).await, 1);

    write_bytes(server, &1u16.to_be_bytes()).await;
    write_bytes(server, &1u16.to_be_bytes()).await;
    write_bytes(server, &Vec::<u8>::from(PixelFormat::rgba())).await;
    write_bytes(server, &4u32.to_be_bytes()).await;
    write_bytes(server, b"test").await;

    let mut set_pixel_format = [0; 20];
    read_exact(server, &mut set_pixel_format).await;
    assert_eq!(set_pixel_format[0], 0);

    let initial_encodings = read_set_encodings(server).await;
    assert_eq!(
        initial_encodings,
        expected_encodings
            .iter()
            .map(|encoding| u32::from(*encoding))
            .collect::<Vec<_>>()
    );
    let mut request = [0; 10];
    read_exact(server, &mut request).await;
    assert_eq!(request[0], 3);
    if confirm_sync_next {
        write_bytes(server, &server_fence(0, &[])).await;
        let mut fence_header = [0; 9];
        read_exact(server, &mut fence_header).await;
        assert_eq!(fence_header[0], 248);
        assert_eq!(
            u32::from_be_bytes(fence_header[4..8].try_into().unwrap()),
            FENCE_SYNC_NEXT | FENCE_REQUEST
        );
        assert_eq!(fence_header[8], 8);
        let mut probe_payload = [0; 8];
        read_exact(server, &mut probe_payload).await;
        let probe_encodings = read_set_encodings(server).await;
        assert_eq!(probe_encodings, initial_encodings);
        write_bytes(server, &server_fence(FENCE_SYNC_NEXT, &probe_payload)).await;
    }

    set_pixel_format[4..].try_into().unwrap()
}

async fn handshake(server: &mut DuplexStream, expected_encodings: &[VncEncoding]) {
    handshake_inner(server, expected_encodings, true).await;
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

async fn connect_with_fence(stream: DuplexStream, encodings: &[VncEncoding]) -> VncClient {
    let client = connect(stream, encodings).await;
    assert!(matches!(event(&client).await, VncEvent::SetResolution(_)));
    assert!(matches!(
        event(&client).await,
        VncEvent::FenceSupport { sync_next: true }
    ));
    client
}

fn display_mode(pixel_format: PixelFormat, encodings: &[VncEncoding]) -> X11Event {
    X11Event::DisplayMode {
        pixel_format,
        encodings: encodings.to_vec(),
    }
}

fn server_fence(flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![248, 0, 0, 0];
    bytes.extend_from_slice(&flags.to_be_bytes());
    bytes.push(payload.len() as u8);
    bytes.extend_from_slice(payload);
    bytes
}

fn tight_pixel() -> Vec<u8> {
    let mut packet = rect_header(
        Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        u32::from(VncEncoding::Tight),
    );
    // Tight FillRect with one RGB pixel and no zlib stream reset.
    packet.extend([0x80, 10, 20, 30]);
    packet
}

fn zrle_pixel() -> Vec<u8> {
    let mut packet = rect_header(
        Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        u32::from(VncEncoding::Zrle),
    );
    // One solid-color ZRLE tile with a one-byte indexed palette entry.
    let mut compressor = ZlibEncoder::new(Vec::new(), Compression::default());
    compressor.write_all(&[1, 0xe0]).unwrap();
    compressor.flush().unwrap();
    let compressed = compressor.get_ref();
    packet.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
    packet.extend_from_slice(compressed);
    packet
}

async fn read_reconfigure(
    server: &mut DuplexStream,
    pixel_format: PixelFormat,
    encodings: &[VncEncoding],
) -> [u8; 8] {
    let mut bytes = vec![0; 41 + encodings.len() * 4];
    read_exact(server, &mut bytes).await;

    assert_eq!(bytes[0], 248);
    assert_eq!(&bytes[1..4], &[0, 0, 0]);
    assert_eq!(
        u32::from_be_bytes(bytes[4..8].try_into().unwrap()),
        FENCE_SYNC_NEXT | FENCE_REQUEST
    );
    assert_eq!(bytes[8], 8);
    let mut payload = [0; 8];
    payload.copy_from_slice(&bytes[9..17]);

    assert_eq!(bytes[17], 0);
    assert_eq!(&bytes[18..21], &[0, 0, 0]);
    assert_eq!(&bytes[21..37], Vec::<u8>::from(pixel_format).as_slice());
    assert_eq!(bytes[37], 2);
    assert_eq!(bytes[38], 0);
    assert_eq!(
        u16::from_be_bytes(bytes[39..41].try_into().unwrap()) as usize,
        encodings.len()
    );
    for (index, &encoding) in encodings.iter().enumerate() {
        let start = 41 + index * 4;
        assert_eq!(
            u32::from_be_bytes(bytes[start..start + 4].try_into().unwrap()),
            u32::from(encoding)
        );
    }
    payload
}

async fn read_set_encodings(server: &mut DuplexStream) -> Vec<u32> {
    let mut first = [0];
    loop {
        timeout(IO_TIMEOUT, server.read_exact(&mut first))
            .await
            .unwrap()
            .unwrap();
        if first[0] == 3 {
            // A closed-loop re-arm request interleaved: it is a 10-byte
            // incremental full-screen framebuffer update request the engine
            // queues after damage updates. Consume it and keep waiting for
            // the expected message.
            let mut rest = [0; 9];
            timeout(IO_TIMEOUT, server.read_exact(&mut rest))
                .await
                .unwrap()
                .unwrap();
            continue;
        }
        break;
    }
    assert_eq!(first[0], 2);
    assert_eq!(read_u8(server).await, 0);
    let count = read_u16(server).await as usize;
    let mut encodings = Vec::with_capacity(count);
    for _ in 0..count {
        encodings.push(read_u32(server).await);
    }
    encodings
}

fn assert_general<T>(result: Result<T, VncError>) {
    assert!(matches!(result, Err(VncError::General(_))));
}

#[tokio::test]
async fn unsolicited_fence_confirms_support_and_requests_receive_responses() {
    let (stream, mut server) = duplex(4096);
    let (request_read, wait_for_request) = oneshot::channel();
    let task = tokio::spawn(async move {
        handshake(&mut server, OLD_ENCODINGS).await;
        write_bytes(
            &mut server,
            &server_fence(
                FENCE_REQUEST | FENCE_BLOCK_BEFORE | FENCE_SYNC_NEXT | 0x100,
                &[0; 64],
            ),
        )
        .await;

        let mut response = [0; 73];
        read_exact(&mut server, &mut response).await;
        assert_eq!(response[0], 248);
        assert_eq!(&response[1..4], &[0, 0, 0]);
        assert_eq!(
            u32::from_be_bytes(response[4..8].try_into().unwrap()),
            FENCE_BLOCK_BEFORE
        );
        assert_eq!(response[8], 64);
        assert_eq!(&response[9..], &[0; 64]);

        write_bytes(&mut server, &[2]).await; // Bell confirms the fence was processed.
        let _payload = read_reconfigure(&mut server, PixelFormat::indexed8(), NEW_ENCODINGS).await;
        request_read.send(()).unwrap();
        wait_closed(&mut server).await;
    });

    let client = connect_with_fence(stream, OLD_ENCODINGS).await;
    assert!(matches!(event(&client).await, VncEvent::Bell));

    timeout(
        IO_TIMEOUT,
        client.input(display_mode(PixelFormat::indexed8(), NEW_ENCODINGS)),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(IO_TIMEOUT, wait_for_request)
        .await
        .unwrap()
        .unwrap();
    timeout(IO_TIMEOUT, client.close()).await.unwrap().unwrap();
    timeout(IO_TIMEOUT, task).await.unwrap().unwrap();
}

#[tokio::test]
async fn display_mode_without_server_fence_support_is_rejected_without_writes() {
    let (stream, mut server) = duplex(4096);
    let (refresh_read, wait_for_refresh) = oneshot::channel();
    let task = tokio::spawn(async move {
        handshake_inner(&mut server, &[VncEncoding::Tight], false).await;
        write_bytes(&mut server, &[2]).await;
        write_bytes(&mut server, &[0, 0, 0, 0]).await;
        let mut refresh = [0; 10];
        read_exact(&mut server, &mut refresh).await;
        assert_eq!(refresh[0], 3);
        refresh_read.send(()).unwrap();
        wait_closed(&mut server).await;
    });

    let client = connect(stream, &[VncEncoding::Tight]).await;
    assert!(matches!(event(&client).await, VncEvent::SetResolution(_)));
    assert!(matches!(event(&client).await, VncEvent::Bell));
    let result = timeout(
        IO_TIMEOUT,
        client.input(display_mode(PixelFormat::indexed8(), NEW_ENCODINGS)),
    )
    .await
    .unwrap();
    assert_general(result);

    timeout(IO_TIMEOUT, client.input(X11Event::Refresh))
        .await
        .unwrap()
        .unwrap();
    timeout(IO_TIMEOUT, wait_for_refresh)
        .await
        .unwrap()
        .unwrap();
    timeout(IO_TIMEOUT, client.close()).await.unwrap().unwrap();
    timeout(IO_TIMEOUT, task).await.unwrap().unwrap();
}

#[tokio::test]
async fn pending_display_mode_rejects_another_mode_and_quality_changes() {
    let (stream, mut server) = duplex(4096);
    let (request_read, wait_for_request) = oneshot::channel();
    let task = tokio::spawn(async move {
        handshake(&mut server, OLD_ENCODINGS).await;
        write_bytes(&mut server, &[2]).await;
        let _payload = read_reconfigure(&mut server, PixelFormat::indexed8(), NEW_ENCODINGS).await;
        request_read.send(()).unwrap();
        wait_closed(&mut server).await;
    });

    let client = connect_with_fence(stream, OLD_ENCODINGS).await;
    assert!(matches!(event(&client).await, VncEvent::Bell));
    timeout(
        IO_TIMEOUT,
        client.input(display_mode(PixelFormat::indexed8(), NEW_ENCODINGS)),
    )
    .await
    .unwrap()
    .unwrap();

    let second = timeout(
        IO_TIMEOUT,
        client.input(display_mode(PixelFormat::rgba(), OLD_ENCODINGS)),
    )
    .await
    .unwrap();
    assert_general(second);
    let quality = timeout(IO_TIMEOUT, client.input(X11Event::QualityLevel(9)))
        .await
        .unwrap();
    assert_general(quality);

    timeout(IO_TIMEOUT, wait_for_request)
        .await
        .unwrap()
        .unwrap();
    timeout(IO_TIMEOUT, client.close()).await.unwrap().unwrap();
    timeout(IO_TIMEOUT, task).await.unwrap().unwrap();
}

#[tokio::test]
async fn fence_boundary_orders_old_tight_pixels_before_new_indexed8_zrle_pixels() {
    let (stream, mut server) = duplex(8192);
    let (release_old_mode, wait_before_new_mode) = oneshot::channel();
    let task = tokio::spawn(async move {
        handshake(&mut server, OLD_ENCODINGS).await;
        write_bytes(&mut server, &[2]).await;
        let payload = read_reconfigure(&mut server, PixelFormat::indexed8(), NEW_ENCODINGS).await;

        write_bytes(&mut server, &server_fence(0, &[0xaa; 8])).await;
        write_bytes(&mut server, &tight_pixel()).await;
        write_bytes(&mut server, &[2]).await;
        timeout(IO_TIMEOUT, wait_before_new_mode)
            .await
            .unwrap()
            .unwrap();

        let mut boundary = server_fence(FENCE_SYNC_NEXT, &payload);
        boundary.extend(zrle_pixel());
        write_bytes(&mut server, &boundary).await;

        let encodings = read_set_encodings(&mut server).await;
        assert_eq!(
            encodings,
            [
                u32::from(VncEncoding::Zrle),
                u32::from(VncEncoding::Fence),
                u32::from(VncEncoding::QualityLevel9),
            ]
        );
        write_bytes(&mut server, &[2]).await;
        wait_closed(&mut server).await;
    });

    let client = connect_with_fence(stream, OLD_ENCODINGS).await;
    assert!(matches!(event(&client).await, VncEvent::Bell));
    timeout(
        IO_TIMEOUT,
        client.input(display_mode(PixelFormat::indexed8(), NEW_ENCODINGS)),
    )
    .await
    .unwrap()
    .unwrap();

    assert!(
        matches!(event(&client).await, VncEvent::RawImage(_, pixels) if pixels == [10, 20, 30, 255])
    );
    assert!(matches!(event(&client).await, VncEvent::Bell));
    assert!(timeout(IO_TIMEOUT, client.poll_event())
        .await
        .unwrap()
        .unwrap()
        .is_none());
    {
        let snapshot = client.inner.lock().await.runtime.snapshot();
        assert_eq!(snapshot.pixel_format.bits_per_pixel, 32);
        assert_eq!(snapshot.encodings, OLD_ENCODINGS);
    }
    release_old_mode.send(()).unwrap();

    assert!(
        matches!(event(&client).await, VncEvent::DisplayModeApplied(format) if format.bits_per_pixel == 8 && format.true_color_flag == 0)
    );
    assert!(matches!(event(&client).await, VncEvent::RawImage(_, pixels) if pixels == [0xe0]));
    {
        let snapshot = client.inner.lock().await.runtime.snapshot();
        assert_eq!(snapshot.pixel_format.bits_per_pixel, 8);
        assert_eq!(snapshot.encodings, NEW_ENCODINGS);
    }

    timeout(IO_TIMEOUT, client.input(X11Event::QualityLevel(9)))
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(event(&client).await, VncEvent::Bell));
    timeout(IO_TIMEOUT, client.close()).await.unwrap().unwrap();
    timeout(IO_TIMEOUT, task).await.unwrap().unwrap();
}

#[test]
fn reconfiguration_payloads_are_unique_and_only_a_matching_fence_commits() {
    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    assert_general(runtime.reconfigure(PixelFormat::indexed8(), NEW_ENCODINGS.to_vec()));
    assert!(runtime.observe_fence(0, &[]).applied.is_none());
    let probe = runtime.begin_fence_probe();
    assert_eq!(
        runtime.observe_fence(FENCE_SYNC_NEXT, &probe).sync_next,
        Some(true)
    );

    let ClientMsg::Reconfigure {
        pixel_format: first_format,
        encodings: first_encodings,
        payload: first_payload,
    } = runtime
        .reconfigure(PixelFormat::indexed8(), NEW_ENCODINGS.to_vec())
        .unwrap()
    else {
        panic!("expected a fenced reconfiguration");
    };
    assert_eq!(first_format.bits_per_pixel, 8);
    assert_eq!(first_encodings, NEW_ENCODINGS);
    assert!(runtime.observe_fence(0, &[0xbb; 8]).applied.is_none());
    assert_general(runtime.reconfigure(PixelFormat::rgba(), OLD_ENCODINGS.to_vec()));
    assert_general(runtime.quality_level(4));
    assert_eq!(runtime.snapshot().pixel_format.bits_per_pixel, 32);

    assert_eq!(
        runtime
            .observe_fence(FENCE_SYNC_NEXT, &first_payload)
            .applied
            .unwrap()
            .bits_per_pixel,
        8
    );
    let ClientMsg::Reconfigure {
        payload: second_payload,
        ..
    } = runtime
        .reconfigure(PixelFormat::rgba(), OLD_ENCODINGS.to_vec())
        .unwrap()
    else {
        panic!("expected a second fenced reconfiguration");
    };
    assert_ne!(first_payload, second_payload);
    assert!(runtime
        .observe_fence(FENCE_SYNC_NEXT, &second_payload)
        .applied
        .is_some());
    assert_eq!(runtime.snapshot().encodings, OLD_ENCODINGS);
}

#[tokio::test]
async fn fence_timeout_requires_reconnect() {
    let (stream, mut server) = duplex(8192);
    let (timed_out, wait_for_timeout) = oneshot::channel();
    let task = tokio::spawn(async move {
        handshake(&mut server, OLD_ENCODINGS).await;
        write_bytes(&mut server, &[2]).await;
        read_reconfigure(&mut server, PixelFormat::indexed8(), NEW_ENCODINGS).await;
        timeout(Duration::from_secs(7), wait_for_timeout)
            .await
            .unwrap()
            .unwrap();
        wait_closed(&mut server).await;
    });

    let client = connect_with_fence(stream, OLD_ENCODINGS).await;
    assert!(matches!(event(&client).await, VncEvent::Bell));
    timeout(
        IO_TIMEOUT,
        client.input(display_mode(PixelFormat::indexed8(), NEW_ENCODINGS)),
    )
    .await
    .unwrap()
    .unwrap();

    let timeout_event = timeout(Duration::from_secs(7), client.recv_event())
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(timeout_event, VncEvent::Error(message) if message.starts_with("VNC Error with message: Display-mode reconfiguration timed out"))
    );
    timeout(IO_TIMEOUT, client.close()).await.unwrap().unwrap();
    timed_out.send(()).unwrap();
    timeout(Duration::from_secs(8), task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn indexed_grayscale_stream_uses_server_palette_and_reports_status() {
    let (stream, mut server) = duplex(8192);
    let task = tokio::spawn(async move {
        let pixel_format = handshake_inner(&mut server, NEW_ENCODINGS, true).await;
        assert_eq!(pixel_format, Vec::<u8>::from(PixelFormat::indexed8()).as_slice());

        let mut color_map = vec![1, 0];
        color_map.extend_from_slice(&0u16.to_be_bytes());
        color_map.extend_from_slice(&256u16.to_be_bytes());
        for value in 0..=255u16 {
            color_map.extend_from_slice(&value.to_be_bytes());
            color_map.extend_from_slice(&value.to_be_bytes());
            color_map.extend_from_slice(&value.to_be_bytes());
        }
        write_bytes(&mut server, &color_map).await;

        let mut frame = rect_header(
            Rect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            u32::from(VncEncoding::Raw),
        );
        frame.push(128);
        write_bytes(&mut server, &frame).await;
        wait_closed_after_damage(&mut server).await;
    });

    let mut connector = VncConnector::new(stream)
        .set_auth_method(async { Ok(String::new()) })
        .set_pixel_format(PixelFormat::indexed8())
        .set_display_status_probe(true)
        .allow_shared(true);
    for &encoding in NEW_ENCODINGS {
        connector = connector.add_encoding(encoding);
    }
    let client = timeout(IO_TIMEOUT, connector.build().unwrap().try_start())
        .await
        .unwrap()
        .unwrap()
        .finish()
        .unwrap();

    assert!(matches!(event(&client).await, VncEvent::SetResolution(_)));
    assert!(matches!(
        event(&client).await,
        VncEvent::FenceSupport { sync_next: true }
    ));
    assert!(matches!(
        event(&client).await,
        VncEvent::ColorMapUpdated(map) if map.is_grayscale()
    ));
    assert!(matches!(
        event(&client).await,
        VncEvent::RawImage(_, pixels) if pixels == [128]
    ));
    assert!(matches!(
        event(&client).await,
        VncEvent::DisplayStatus {
            grayscale_supported: true,
            tight_observed: false,
            jpeg_observed: false,
            framebuffer_observed: true,
            raw_observed: true,
            full_update: true,
        }
    ));
    client.close().await.unwrap();
    task.await.unwrap();
}

#[tokio::test]
async fn realvnc_jpeg_updates_enable_quality_modes() {
    let (stream, mut server) = duplex(8192);
    let jpeg = vec![
        0xff, 0xd8, // SOI
        0xff, 0xe0, 0x00, 0x02, // APP0
        0xff, 0xdb, 0x00, 0x02, // DQT
        0xff, 0xc0, 0x00, 0x02, // SOF0
        0xff, 0xc4, 0x00, 0x02, // DHT
        0xff, 0xda, 0x00, 0x02, // SOS
        0x00, // Entropy-coded byte
        0xff, 0xd9, // EOI
    ];
    let expected_jpeg = jpeg.clone();
    let task = tokio::spawn(async move {
        handshake_inner(&mut server, JPEG_ENCODINGS, true).await;
        let mut frame = rect_header(
            Rect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            u32::from(VncEncoding::Jpeg),
        );
        frame.extend_from_slice(&jpeg);
        write_bytes(&mut server, &frame).await;
        wait_closed_after_damage(&mut server).await;
    });

    let mut connector = VncConnector::new(stream)
        .set_auth_method(async { Ok(String::new()) })
        .set_pixel_format(PixelFormat::rgba())
        .set_display_status_probe(true)
        .allow_shared(true);
    for &encoding in JPEG_ENCODINGS {
        connector = connector.add_encoding(encoding);
    }
    let client = timeout(IO_TIMEOUT, connector.build().unwrap().try_start())
        .await
        .unwrap()
        .unwrap()
        .finish()
        .unwrap();

    assert!(matches!(event(&client).await, VncEvent::SetResolution(_)));
    assert!(matches!(
        event(&client).await,
        VncEvent::FenceSupport { sync_next: true }
    ));
    assert!(matches!(
        event(&client).await,
        VncEvent::JpegImage(rect, data) if rect.width == 1 && data == expected_jpeg
    ));
    assert!(matches!(
        event(&client).await,
        VncEvent::DisplayStatus {
            tight_observed: true,
            jpeg_observed: true,
            framebuffer_observed: true,
            raw_observed: false,
            full_update: true,
            ..
        }
    ));
    client.close().await.unwrap();
    task.await.unwrap();
}

#[test]
fn encoding_only_display_changes_do_not_require_fence() {
    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    let ClientMsg::ApplyDisplayEncodings {
        pixel_format,
        encodings,
        ..
    } = runtime
        .reconfigure(PixelFormat::rgba(), NEW_ENCODINGS.to_vec())
        .unwrap()
    else {
        panic!("expected an immediate encoding-only change");
    };
    assert_eq!(pixel_format, PixelFormat::rgba());
    assert_eq!(encodings, NEW_ENCODINGS);
    assert_eq!(runtime.snapshot().encodings, NEW_ENCODINGS);
}

#[test]
fn late_fence_announcement_still_gets_a_sync_next_probe() {
    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    assert!(runtime.expire_fence_announcement());
    assert!(!runtime.expire_fence_announcement());
    runtime.observe_fence(0, &[]);
    assert!(runtime.needs_fence_probe());
    let probe = runtime.begin_fence_probe();
    assert_eq!(
        runtime.observe_fence(FENCE_SYNC_NEXT, &probe).sync_next,
        Some(true)
    );
}

#[test]
fn fence_probe_requires_sync_next_before_pixel_format_changes() {
    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    let probe = runtime.begin_fence_probe();
    assert_eq!(runtime.observe_fence(0, &probe).sync_next, Some(false));
    assert_general(runtime.reconfigure(PixelFormat::indexed8(), NEW_ENCODINGS.to_vec()));
}

#[test]
fn full_update_probe_waits_for_an_isolated_request() {
    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    runtime.enable_status_probe();
    let rect = Rect {
        x: 0,
        y: 0,
        width: 2,
        height: 1,
    };
    assert!(matches!(
        runtime.request_update(rect, true),
        ClientMsg::FramebufferUpdateRequest(_, 1)
    ));
    assert!(matches!(runtime.request_update(rect, false), ClientMsg::Noop));
    runtime.observe_encoding(VncEncoding::Zrle, false);
    let (status, requests) = runtime.complete_update((2, 1), true);
    assert!(status.is_none());
    assert!(matches!(
        requests.as_slice(),
        [ClientMsg::FramebufferUpdateRequest(_, 0)]
    ));
    runtime.observe_encoding(VncEncoding::Tight, true);
    let (status, requests) = runtime.complete_update((2, 1), true);
    assert!(matches!(
        requests.as_slice(),
        [ClientMsg::FramebufferUpdateRequest(_, 1)]
    ));
    assert!(matches!(
        status,
        Some(VncEvent::DisplayStatus {
            tight_observed: true,
            jpeg_observed: true,
            ..
        })
    ));
}

#[test]
fn a_damage_update_rearms_and_never_double_requests() {
    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    let rect = Rect {
        x: 0,
        y: 0,
        width: 2,
        height: 1,
    };
    // The connection arms the initial (non-incremental) request itself.
    assert!(matches!(
        runtime.request_update(rect, false),
        ClientMsg::FramebufferUpdateRequest(_, 0)
    ));
    // Completing an update that carried framebuffer rectangles re-arms the
    // incremental request inside the same locked section that releases the
    // slot, so the server can push the next damage pass immediately.
    runtime.observe_encoding(VncEncoding::Zrle, false);
    let (status, requests) = runtime.complete_update((2, 1), true);
    assert!(status.is_none());
    assert!(matches!(
        requests.as_slice(),
        [ClientMsg::FramebufferUpdateRequest(_, 1)]
    ));
    // The re-arm occupies the slot, so further requests are suppressed and a
    // full refresh defers.
    assert!(matches!(runtime.request_update(rect, true), ClientMsg::Noop));
    assert!(matches!(runtime.request_update(rect, false), ClientMsg::Noop));
    // An update without framebuffer rectangles releases the slot without
    // re-arming; the deferred full refresh goes out instead.
    let (_, requests) = runtime.complete_update((2, 1), false);
    assert!(matches!(
        requests.as_slice(),
        [ClientMsg::FramebufferUpdateRequest(_, 0)]
    ));
    // A pending display-mode reconfiguration suppresses the re-arm as well.
    let probe = runtime.begin_fence_probe();
    assert_eq!(
        runtime.observe_fence(FENCE_SYNC_NEXT, &probe).sync_next,
        Some(true)
    );
    assert!(matches!(
        runtime.reconfigure(PixelFormat::indexed8(), NEW_ENCODINGS.to_vec()),
        Ok(ClientMsg::Reconfigure { .. })
    ));
    runtime.observe_encoding(VncEncoding::Zrle, false);
    let (_, requests) = runtime.complete_update((2, 1), true);
    assert!(requests.is_empty());
}

#[test]
fn cursor_only_full_updates_remain_quality_inconclusive() {
    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    runtime.enable_status_probe();
    runtime.request_update(
        Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        false,
    );
    runtime.observe_encoding(VncEncoding::CursorPseudo, false);
    let (status, requests) = runtime.complete_update((1, 1), false);
    assert!(requests.is_empty());
    assert!(matches!(
        status,
        Some(VncEvent::DisplayStatus {
            tight_observed: false,
            framebuffer_observed: false,
            raw_observed: false,
            full_update: true,
            ..
        })
    ));
}

#[test]
fn full_update_status_reports_palette_and_encoding_observations() {
    let runtime = RuntimeConfig::new(PixelFormat::indexed8(), NEW_ENCODINGS.to_vec());
    runtime.enable_status_probe();
    assert!(matches!(
        runtime.request_update(
            Rect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            false,
        ),
        ClientMsg::FramebufferUpdateRequest(_, 0)
    ));
    runtime
        .set_color_map(128, &[[128, 128, 128]])
        .unwrap();
    runtime.observe_encoding(VncEncoding::Zrle, false);
    let (status, requests) = runtime.complete_update((1, 1), true);
    assert!(matches!(
        requests.as_slice(),
        [ClientMsg::FramebufferUpdateRequest(_, 1)]
    ));
    let VncEvent::DisplayStatus {
        grayscale_supported,
        tight_observed,
        jpeg_observed,
        framebuffer_observed,
        raw_observed,
        full_update,
    } = status.unwrap()
    else {
        panic!("expected display status");
    };
    assert!(grayscale_supported);
    assert!(!tight_observed);
    assert!(!jpeg_observed);
    assert!(framebuffer_observed);
    assert!(!raw_observed);
    assert!(full_update);
    assert!(runtime.complete_update((1, 1), false).0.is_none());

    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    runtime.enable_status_probe();
    runtime.request_update(
        Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        false,
    );
    runtime.observe_encoding(VncEncoding::Tight, false);
    runtime.observe_encoding(VncEncoding::Tight, true);
    let VncEvent::DisplayStatus {
        tight_observed,
        jpeg_observed,
        raw_observed,
        ..
    } = runtime.complete_update((1, 1), true).0.unwrap()
    else {
        panic!("expected display status");
    };
    assert!(tight_observed);
    assert!(jpeg_observed);
    assert!(!raw_observed);

    let runtime = RuntimeConfig::new(PixelFormat::rgba(), OLD_ENCODINGS.to_vec());
    runtime.enable_status_probe();
    runtime.request_update(
        Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        },
        false,
    );
    runtime.observe_encoding(VncEncoding::Jpeg, true);
    let VncEvent::DisplayStatus {
        tight_observed,
        jpeg_observed,
        framebuffer_observed,
        raw_observed,
        ..
    } = runtime.complete_update((1, 1), true).0.unwrap()
    else {
        panic!("expected display status");
    };
    assert!(tight_observed);
    assert!(jpeg_observed);
    assert!(framebuffer_observed);
    assert!(!raw_observed);
}

#[tokio::test]
async fn colour_map_message_scales_components_and_rejects_invalid_ranges() {
    let mut bytes = vec![1, 0];
    bytes.extend_from_slice(&0u16.to_be_bytes());
    bytes.extend_from_slice(&2u16.to_be_bytes());
    let colors: [[u16; 3]; 2] = [[0, 0, 0], [65535, 32768, 65535]];
    for color in colors {
        for component in color {
            bytes.extend_from_slice(&component.to_be_bytes());
        }
    }
    let mut reader = bytes.as_slice();
    let ServerMsg::SetColorMapEntries { first, colors } = ServerMsg::read(&mut reader)
        .await
        .unwrap()
    else {
        panic!("expected colour map entries");
    };
    assert_eq!(first, 0);
    assert_eq!(colors, vec![[0, 0, 0], [255, 128, 255]]);

    let invalid = vec![1, 0, 0, 255, 0, 2];
    let result = ServerMsg::read(&mut invalid.as_slice()).await;
    assert!(matches!(result, Err(VncError::InvalidImageData)));
}

#[tokio::test]
async fn fence_parser_consumes_only_its_payload_and_rejects_oversized_payloads() {
    let mut bytes = server_fence(FENCE_BLOCK_BEFORE, &[1, 2, 3]);
    bytes.push(2); // The next message is Bell.
    let mut reader = bytes.as_slice();
    let ServerMsg::Fence(fence) = timeout(IO_TIMEOUT, ServerMsg::read(&mut reader))
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected a server fence");
    };
    assert_eq!(fence.flags, FENCE_BLOCK_BEFORE);
    assert_eq!(fence.payload, [1, 2, 3]);
    assert!(matches!(
        timeout(IO_TIMEOUT, ServerMsg::read(&mut reader))
            .await
            .unwrap()
            .unwrap(),
        ServerMsg::Bell
    ));

    let mut oversized = server_fence(0, &[]);
    oversized[8] = 65;
    assert!(matches!(
        timeout(IO_TIMEOUT, ServerMsg::read(&mut oversized.as_slice()))
            .await
            .unwrap(),
        Err(VncError::InvalidImageData)
    ));
}
