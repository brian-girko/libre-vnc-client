use crate::{Rect, VncError, VncEvent};
use std::future::Future;
use tokio::io::{AsyncRead, AsyncReadExt};

const MAX_JPEG_BYTES: usize = crate::limits::MAX_COMPRESSED;
const MAX_SEGMENTS: usize = 4096;

const SOI: u8 = 0xd8;
const EOI: u8 = 0xd9;
const TEM: u8 = 0x01;
const DHT: u8 = 0xc4;
const DQT: u8 = 0xdb;
const SOS: u8 = 0xda;

#[derive(Clone)]
struct Segment {
    marker: u8,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub struct Decoder {
    quant_tables: Vec<Segment>,
    huffman_tables: Vec<Segment>,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn decode<S, F, Fut>(
        &mut self,
        rect: &Rect,
        input: &mut S,
        output_func: &F,
    ) -> Result<(), VncError>
    where
        S: AsyncRead + Unpin,
        F: Fn(VncEvent) -> Fut,
        Fut: Future<Output = Result<(), VncError>>,
    {
        crate::limits::dimensions(rect.width, rect.height)?;

        let mut segments = Vec::new();
        let mut pending = None;
        let mut total_bytes = 0usize;

        loop {
            if segments.len() >= MAX_SEGMENTS {
                return Err(VncError::InvalidImageData);
            }

            let segment = Self::read_segment(
                input,
                &mut pending,
                MAX_JPEG_BYTES - total_bytes,
            )
            .await?;
            total_bytes = total_bytes
                .checked_add(segment.bytes.len())
                .filter(|length| *length <= MAX_JPEG_BYTES)
                .ok_or(VncError::InvalidImageData)?;

            let finished = segment.marker == EOI;
            segments.push(segment);
            if finished {
                break;
            }
        }

        let sof_index = segments
            .iter()
            .position(|segment| segment.marker == 0xc0 || segment.marker == 0xc2)
            .ok_or(VncError::InvalidImageData)?;

        let quant_tables: Vec<_> = segments
            .iter()
            .filter(|segment| segment.marker == DQT)
            .cloned()
            .collect();
        let huffman_tables: Vec<_> = segments
            .iter()
            .filter(|segment| segment.marker == DHT)
            .cloned()
            .collect();

        if quant_tables.is_empty() {
            Self::insert_segments(&mut segments, sof_index + 1, &self.quant_tables)?;
        }
        if huffman_tables.is_empty() {
            Self::insert_segments(&mut segments, sof_index + 1, &self.huffman_tables)?;
        }

        let image = Self::assemble(segments)?;
        output_func(VncEvent::JpegImage(*rect, image)).await?;

        if !quant_tables.is_empty() {
            self.quant_tables = quant_tables;
        }
        if !huffman_tables.is_empty() {
            self.huffman_tables = huffman_tables;
        }

        Ok(())
    }

    async fn read_segment<S>(
        input: &mut S,
        pending: &mut Option<u8>,
        remaining: usize,
    ) -> Result<Segment, VncError>
    where
        S: AsyncRead + Unpin,
    {
        if remaining < 2 {
            return Err(VncError::InvalidImageData);
        }

        let (mut bytes, marker) = Self::read_marker(input, pending, remaining).await?;
        if marker == 0x00 {
            return Err(VncError::InvalidImageData);
        }

        if marker == SOI || marker == EOI || marker == TEM || (0xd0..=0xd7).contains(&marker) {
            return Ok(Segment { marker, bytes });
        }

        if remaining - bytes.len() < 2 {
            return Err(VncError::InvalidImageData);
        }

        let mut length_bytes = [0u8; 2];
        input.read_exact(&mut length_bytes).await?;
        let length = usize::from(u16::from_be_bytes(length_bytes));
        if length < 2 {
            return Err(VncError::InvalidImageData);
        }

        let payload_length = length - 2;
        if payload_length > remaining - bytes.len() - 2 {
            return Err(VncError::InvalidImageData);
        }

        Self::append_bounded(&mut bytes, &length_bytes, remaining)?;
        bytes
            .try_reserve(payload_length)
            .map_err(|_| VncError::InvalidImageData)?;
        let payload_start = bytes.len();
        bytes.resize(payload_start + payload_length, 0);
        input.read_exact(&mut bytes[payload_start..]).await?;

        if marker == SOS {
            Self::read_entropy(input, pending, &mut bytes, remaining).await?;
        }

        Ok(Segment { marker, bytes })
    }

    async fn read_marker<S>(
        input: &mut S,
        pending: &mut Option<u8>,
        remaining: usize,
    ) -> Result<(Vec<u8>, u8), VncError>
    where
        S: AsyncRead + Unpin,
    {
        let mut bytes = Vec::with_capacity(2);
        if pending.is_some() {
            bytes.push(0xff);
        } else {
            let prefix = input.read_u8().await?;
            if prefix != 0xff {
                return Err(VncError::InvalidImageData);
            }
            bytes.push(prefix);
        }

        loop {
            if bytes.len() >= remaining {
                return Err(VncError::InvalidImageData);
            }

            let marker = if let Some(byte) = pending.take() {
                byte
            } else {
                input.read_u8().await?
            };

            if marker == 0xff {
                Self::append_bounded(&mut bytes, &[0xff], remaining)?;
            } else {
                Self::append_bounded(&mut bytes, &[marker], remaining)?;
                return Ok((bytes, marker));
            }
        }
    }

    async fn read_entropy<S>(
        input: &mut S,
        pending: &mut Option<u8>,
        bytes: &mut Vec<u8>,
        remaining: usize,
    ) -> Result<(), VncError>
    where
        S: AsyncRead + Unpin,
    {
        loop {
            let byte = input.read_u8().await?;
            if byte != 0xff {
                Self::append_bounded(bytes, &[byte], remaining)?;
                continue;
            }

            let next = input.read_u8().await?;
            if next == 0x00 || (0xd0..=0xd7).contains(&next) {
                Self::append_bounded(bytes, &[0xff, next], remaining)?;
                continue;
            }

            *pending = Some(next);
            break;
        }

        Ok(())
    }

    fn append_bounded(bytes: &mut Vec<u8>, extra: &[u8], limit: usize) -> Result<(), VncError> {
        let new_length = bytes
            .len()
            .checked_add(extra.len())
            .filter(|length| *length <= limit)
            .ok_or(VncError::InvalidImageData)?;
        if new_length > bytes.len() {
            bytes
                .try_reserve(extra.len())
                .map_err(|_| VncError::InvalidImageData)?;
            bytes.extend_from_slice(extra);
        }
        Ok(())
    }

    fn insert_segments(
        segments: &mut Vec<Segment>,
        index: usize,
        cached: &[Segment],
    ) -> Result<(), VncError> {
        if cached.is_empty() {
            return Ok(());
        }

        segments
            .len()
            .checked_add(cached.len())
            .filter(|count| *count <= MAX_SEGMENTS)
            .ok_or(VncError::InvalidImageData)?;
        segments
            .iter()
            .map(|segment| segment.bytes.len())
            .chain(cached.iter().map(|segment| segment.bytes.len()))
            .try_fold(0usize, |total, length| total.checked_add(length))
            .filter(|length| *length <= MAX_JPEG_BYTES)
            .ok_or(VncError::InvalidImageData)?;

        segments.splice(index..index, cached.iter().cloned());
        Ok(())
    }

    fn assemble(segments: Vec<Segment>) -> Result<Vec<u8>, VncError> {
        let length = segments
            .iter()
            .map(|segment| segment.bytes.len())
            .try_fold(0usize, |total, length| total.checked_add(length))
            .filter(|length| *length <= MAX_JPEG_BYTES)
            .ok_or(VncError::InvalidImageData)?;

        let mut image = Vec::new();
        image
            .try_reserve_exact(length)
            .map_err(|_| VncError::InvalidImageData)?;
        for segment in segments {
            image.extend_from_slice(&segment.bytes);
        }
        Ok(image)
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::io::ErrorKind;
    use std::pin::Pin;
    use std::sync::Mutex;
    use std::task::{Context, Poll};
    use tokio::io::ReadBuf;

    const RECT: Rect = Rect {
        x: 4,
        y: 7,
        width: 2,
        height: 3,
    };

    fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
        let length = payload.len() + 2;
        assert!(length <= u16::MAX as usize);
        let mut bytes = vec![0xff, marker];
        bytes.extend_from_slice(&(length as u16).to_be_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }

    fn sof(marker: u8) -> Vec<u8> {
        segment(marker, &[8, 0, 1, 0, 1, 1, 1, 0x11, 0])
    }

    fn sos() -> Vec<u8> {
        segment(SOS, &[1, 1, 0, 0, 0x3f, 0])
    }

    async fn decode_reader<S>(decoder: &mut Decoder, input: &mut S) -> Result<Vec<u8>, VncError>
    where
        S: AsyncRead + Unpin,
    {
        let output = Mutex::new(Vec::new());
        decoder
            .decode(&RECT, input, &|event| {
                output.lock().unwrap().push(event);
                async { Ok(()) }
            })
            .await?;

        let events = output.into_inner().unwrap();
        assert_eq!(events.len(), 1);
        match &events[0] {
            VncEvent::JpegImage(rect, bytes) => {
                assert_eq!(
                    (rect.x, rect.y, rect.width, rect.height),
                    (RECT.x, RECT.y, RECT.width, RECT.height)
                );
                Ok(bytes.clone())
            }
            _ => panic!("decoder emitted a non-JPEG event"),
        }
    }

    async fn decode(decoder: &mut Decoder, input: &[u8]) -> Result<(Vec<u8>, Vec<u8>), VncError> {
        let mut reader = input;
        let image = decode_reader(decoder, &mut reader).await?;
        Ok((image, reader.to_vec()))
    }

    fn stream(parts: &[&[u8]], entropy: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0xff, SOI];
        for part in parts {
            bytes.extend_from_slice(part);
        }
        bytes.extend_from_slice(entropy);
        bytes.extend_from_slice(&[0xff, EOI]);
        bytes
    }

    #[tokio::test]
    async fn complete_stream_is_emitted_without_consuming_following_data() {
        let app = segment(0xe0, &[1, 2]);
        let quant = segment(DQT, &[0, 0x11]);
        let frame = sof(0xc0);
        let huffman = segment(DHT, &[0, 0x22]);
        let scan = sos();
        let expected = stream(&[&app, &quant, &frame, &huffman, &scan], &[0x12, 0x34]);

        let mut input = expected.clone();
        let trailing = [0xaa, 0xbb, 0xcc];
        input.extend_from_slice(&trailing);
        let (image, remaining) = decode(&mut Decoder::new(), &input).await.unwrap();

        assert_eq!(image, expected);
        assert_eq!(remaining, trailing);
    }

    #[tokio::test]
    async fn sof2_reassembles_missing_tables_from_the_cache() {
        let quant = segment(DQT, &[0, 0x11]);
        let huffman = segment(DHT, &[0, 0x22]);
        let first_frame = sof(0xc0);
        let scan = sos();
        let first = stream(&[&quant, &first_frame, &huffman, &scan], &[0x01, 0x02]);
        let mut decoder = Decoder::new();
        assert_eq!(decode(&mut decoder, &first).await.unwrap().0, first);

        let second_frame = sof(0xc2);
        let second = stream(&[&second_frame, &scan], &[0x03, 0x04]);
        let expected = stream(&[&second_frame, &huffman, &quant, &scan], &[0x03, 0x04]);
        assert_eq!(decode(&mut decoder, &second).await.unwrap().0, expected);
        assert_eq!(decode(&mut decoder, &second).await.unwrap().0, expected);
    }

    #[tokio::test]
    async fn cached_table_types_are_replaced_independently() {
        let old_quant = segment(DQT, &[0, 0x11]);
        let old_huffman = segment(DHT, &[0, 0x22]);
        let new_quant = segment(DQT, &[0, 0x33]);
        let new_huffman = segment(DHT, &[0, 0x44]);
        let frame = sof(0xc0);
        let scan = sos();
        let mut decoder = Decoder::new();

        let initial = stream(&[&old_quant, &frame, &old_huffman, &scan], &[1]);
        decode(&mut decoder, &initial).await.unwrap();

        let quant_only = stream(&[&new_quant, &frame, &scan], &[2]);
        let quant_only_expected = stream(&[&new_quant, &frame, &old_huffman, &scan], &[2]);
        assert_eq!(
            decode(&mut decoder, &quant_only).await.unwrap().0,
            quant_only_expected
        );

        let huffman_only = stream(&[&new_huffman, &frame, &scan], &[3]);
        let huffman_only_expected =
            stream(&[&new_huffman, &frame, &new_quant, &scan], &[3]);
        assert_eq!(
            decode(&mut decoder, &huffman_only).await.unwrap().0,
            huffman_only_expected
        );

        let omitted = stream(&[&frame, &scan], &[4]);
        let omitted_expected = stream(&[&frame, &new_huffman, &new_quant, &scan], &[4]);
        assert_eq!(decode(&mut decoder, &omitted).await.unwrap().0, omitted_expected);
    }

    #[tokio::test]
    async fn stuffed_and_restart_bytes_are_preserved_in_scan_data() {
        let frame = sof(0xc0);
        let scan = sos();
        let entropy = [
            0x10, 0xff, 0x00, 0x20, 0xff, 0xd0, 0x30, 0xff, 0xd3, 0x40, 0xff, 0xd7, 0x50,
        ];
        let input = stream(&[&frame, &scan], &entropy);
        let (image, remaining) = decode(&mut Decoder::new(), &input).await.unwrap();
        assert_eq!(image, input);
        assert!(remaining.is_empty());
    }

    struct OneByteReader<'a> {
        remaining: &'a [u8],
    }

    impl AsyncRead for OneByteReader<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            output: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            if self.remaining.is_empty() {
                return Poll::Ready(Ok(()));
            }

            let byte = [self.remaining[0]];
            self.remaining = &self.remaining[1..];
            output.put_slice(&byte);
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn one_byte_reads_handle_entropy_and_eoi_buffer_boundaries() {
        let frame = sof(0xc0);
        let scan = sos();
        let expected = stream(
            &[&frame, &scan],
            &[0x11, 0xff, 0x00, 0x22, 0xff, 0xd2, 0x33],
        );
        let mut input = expected.clone();
        let trailing = [0x90, 0x91];
        input.extend_from_slice(&trailing);

        let mut reader = OneByteReader {
            remaining: &input,
        };
        let image = decode_reader(&mut Decoder::new(), &mut reader).await.unwrap();
        assert_eq!(image, expected);
        assert_eq!(reader.remaining, trailing.as_slice());
    }

    #[tokio::test]
    async fn malformed_markers_and_segment_lengths_are_rejected() {
        for input in [
            vec![0x00, 0xd8],
            vec![0xff, 0x00],
            vec![0xff, 0xe0, 0x00, 0x00],
            vec![0xff, 0xe0, 0x00, 0x01],
            vec![0xff, SOI, 0xff, EOI],
            vec![0xff, SOI, 0xff, 0xc1, 0x00, 0x02, 0xff, EOI],
        ] {
            let result = decode(&mut Decoder::new(), &input).await;
            assert!(
                matches!(result, Err(VncError::InvalidImageData)),
                "unexpected result for {input:?}"
            );
        }
    }

    #[tokio::test]
    async fn truncated_streams_report_unexpected_eof() {
        let frame = sof(0xc0);
        let scan = sos();
        let mut complete = stream(&[&frame, &scan], &[0x12, 0x34]);
        let without_eoi = complete[..complete.len() - 2].to_vec();
        complete.pop();

        for input in [
            vec![0xff],
            vec![0xff, 0xe0],
            vec![0xff, 0xe0, 0x00],
            vec![0xff, 0xe0, 0x00, 0x04, 0xaa],
            vec![0xff, SOI],
            without_eoi,
            complete,
        ] {
            let result = decode(&mut Decoder::new(), &input).await;
            assert!(
                matches!(
                    result,
                    Err(VncError::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof
                ),
                "unexpected result for {input:?}"
            );
        }
    }

    #[tokio::test]
    async fn eoi_terminates_the_image_even_when_sof_is_missing() {
        let result = decode(
            &mut Decoder::new(),
            &[0xff, SOI, 0xff, EOI, 0xff, SOI],
        )
        .await;
        assert!(matches!(result, Err(VncError::InvalidImageData)));
    }

    #[tokio::test]
    async fn marker_fill_bytes_are_preserved() {
        let frame = sof(0xc0);
        let scan = sos();
        let mut input = vec![0xff, 0xff, SOI];
        input.extend_from_slice(&frame);
        input.extend_from_slice(&scan);
        input.extend_from_slice(&[0x34, 0xff, 0xff, EOI]);
        let (image, remaining) = decode(&mut Decoder::new(), &input).await.unwrap();
        assert_eq!(image, input);
        assert!(remaining.is_empty());
        assert_eq!(&image[..2], &[0xff, 0xff]);
        assert_eq!(&image[image.len() - 3..], &[0xff, 0xff, EOI]);
    }

    #[tokio::test]
    async fn output_errors_are_propagated() {
        let frame = sof(0xc0);
        let scan = sos();
        let input = stream(&[&frame, &scan], &[0x01]);
        let mut decoder = Decoder::new();
        let mut reader = input.as_slice();
        let result = decoder
            .decode(&RECT, &mut reader, &|_| async {
                Err(VncError::General("output failed".into()))
            })
            .await;
        assert!(matches!(
            result,
            Err(VncError::General(message)) if message == "output failed"
        ));
    }
}
