use std::io;

use bytes::{Buf, Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const CONTINUATION: u8 = 0;
pub(super) const TEXT: u8 = 1;
const BINARY: u8 = 2;
pub(super) const CLOSE: u8 = 8;
pub(super) const PING: u8 = 9;
pub(super) const PONG: u8 = 10;

pub(super) struct FrameReader<I> {
    io: I,
    buffer: BytesMut,
    fragmented: Option<(u8, BytesMut)>,
    limit: usize,
}

pub(super) enum Message {
    Text(Bytes),
    Close(Bytes),
    Ping(Bytes),
    Pong,
    Binary,
}

pub(super) enum ReadError {
    Io,
    Protocol,
    TooLarge,
    InvalidText,
}

struct Header {
    opcode: u8,
    final_frame: bool,
    payload_bytes: usize,
    header_bytes: usize,
    mask: [u8; 4],
}

impl<I: AsyncRead + Unpin> FrameReader<I> {
    pub(super) fn new(io: I, limit: usize) -> Self {
        Self {
            io,
            buffer: BytesMut::new(),
            fragmented: None,
            limit,
        }
    }

    /// Safe to cancel during an incomplete frame. Only completed reads advance
    /// the buffer and partial messages stay with the connection.
    pub(super) async fn next(&mut self) -> Result<Message, ReadError> {
        loop {
            let (header, payload) = self.read_frame().await?;
            if header.opcode >= CLOSE {
                return control(header.opcode, payload.freeze());
            }
            if let Some(message) = self.data(header, payload)? {
                return Ok(message);
            }
        }
    }

    async fn read_frame(&mut self) -> Result<(Header, BytesMut), ReadError> {
        loop {
            if let Some(header) = parse_header(&self.buffer, self.limit)? {
                let end = header.header_bytes + header.payload_bytes;
                if self.buffer.len() >= end {
                    self.buffer.advance(header.header_bytes);
                    let mut payload = self.buffer.split_to(header.payload_bytes);
                    for (index, byte) in payload.iter_mut().enumerate() {
                        *byte ^= header.mask[index % 4];
                    }
                    return Ok((header, payload));
                }
            }
            let mut chunk = [0; 4096];
            let count = self.io.read(&mut chunk).await.map_err(|_| ReadError::Io)?;
            if count == 0 {
                return Err(ReadError::Io);
            }
            self.buffer.extend_from_slice(&chunk[..count]);
        }
    }

    fn data(&mut self, header: Header, payload: BytesMut) -> Result<Option<Message>, ReadError> {
        let (opcode, bytes) = match (header.opcode, self.fragmented.take()) {
            (CONTINUATION, Some((opcode, mut bytes))) => {
                if payload.len() > self.limit - bytes.len() {
                    return Err(ReadError::TooLarge);
                }
                bytes.extend_from_slice(&payload);
                (opcode, bytes)
            }
            (TEXT | BINARY, None) => (header.opcode, payload),
            _ => return Err(ReadError::Protocol),
        };
        if !header.final_frame {
            self.fragmented = Some((opcode, bytes));
            return Ok(None);
        }
        if opcode == BINARY {
            return Ok(Some(Message::Binary));
        }
        std::str::from_utf8(&bytes).map_err(|_| ReadError::InvalidText)?;
        Ok(Some(Message::Text(bytes.freeze())))
    }
}

fn parse_header(input: &[u8], limit: usize) -> Result<Option<Header>, ReadError> {
    let [first, second, ..] = input else {
        return Ok(None);
    };
    let opcode = first & 0x0f;
    let final_frame = first & 0x80 != 0;
    let short = second & 0x7f;
    if first & 0x70 != 0
        || second & 0x80 == 0
        || !matches!(opcode, CONTINUATION | TEXT | BINARY | CLOSE | PING | PONG)
        || (opcode >= CLOSE && (!final_frame || short > 125))
    {
        return Err(ReadError::Protocol);
    }
    let (offset, minimum) = match short {
        126 => (4, 126),
        127 => (10, 65_536),
        _ => (2, 0),
    };
    let Some(mask) = input.get(offset..offset + 4) else {
        return Ok(None);
    };
    let bytes = match offset {
        4 => u64::from(u16::from_be_bytes(input[2..4].try_into().unwrap())),
        10 => u64::from_be_bytes(input[2..10].try_into().unwrap()),
        _ => u64::from(short),
    };
    if bytes < minimum || bytes >= (1 << 63) {
        return Err(ReadError::Protocol);
    }
    if opcode < CLOSE && bytes > limit as u64 {
        return Err(ReadError::TooLarge);
    }
    Ok(Some(Header {
        opcode,
        final_frame,
        payload_bytes: bytes as usize,
        header_bytes: offset + 4,
        mask: mask.try_into().unwrap(),
    }))
}

fn control(opcode: u8, payload: Bytes) -> Result<Message, ReadError> {
    match opcode {
        PING => Ok(Message::Ping(payload)),
        PONG => Ok(Message::Pong),
        CLOSE => {
            if !payload.is_empty() {
                let Some(code) = payload.get(..2) else {
                    return Err(ReadError::Protocol);
                };
                let code = u16::from_be_bytes(code.try_into().unwrap());
                if !matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999) {
                    return Err(ReadError::Protocol);
                }
                std::str::from_utf8(&payload[2..]).map_err(|_| ReadError::InvalidText)?;
            }
            Ok(Message::Close(payload))
        }
        _ => unreachable!("data frames are dispatched separately"),
    }
}

pub(super) async fn write<I: AsyncWrite + Unpin>(
    io: &mut I,
    opcode: u8,
    payload: &[u8],
) -> io::Result<()> {
    let mut header = [0; 10];
    header[0] = 0x80 | opcode;
    let header_len = if payload.len() <= 125 {
        header[1] = payload.len() as u8;
        2
    } else if let Ok(len) = u16::try_from(payload.len()) {
        header[1] = 126;
        header[2..4].copy_from_slice(&len.to_be_bytes());
        4
    } else {
        header[1] = 127;
        header[2..].copy_from_slice(&(payload.len() as u64).to_be_bytes());
        10
    };
    io.write_all(&header[..header_len]).await?;
    io.write_all(payload).await?;
    io.flush().await
}
