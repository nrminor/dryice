//! Async versions of file header and block header I/O.

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    block::header::BlockHeader,
    error::DryIceError,
    format::{self, FILE_HEADER_SIZE, V2_BLOCK_HEADER_SIZE},
};

pub(crate) async fn write_file_header<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    version: u16,
) -> Result<(), DryIceError> {
    let mut buf = [0u8; FILE_HEADER_SIZE];
    format::write_file_header(&mut buf.as_mut_slice(), version)?;
    writer.write_all(&buf).await?;
    Ok(())
}

pub(crate) async fn read_file_header<R: AsyncReadExt + Unpin>(
    reader: &mut R,
) -> Result<(u16, u16), DryIceError> {
    let mut buf = [0u8; FILE_HEADER_SIZE];
    reader.read_exact(&mut buf).await?;
    format::read_file_header(&mut buf.as_slice())
}

pub(crate) async fn write_block_header<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    header: &BlockHeader,
    version: u16,
) -> Result<(), DryIceError> {
    let mut buf = [0u8; V2_BLOCK_HEADER_SIZE];
    format::write_block_header(&mut buf.as_mut_slice(), header, version)?;
    writer
        .write_all(&buf[..format::block_header_size(version)])
        .await?;
    Ok(())
}

pub(crate) async fn read_block_header<R: AsyncReadExt + Unpin>(
    reader: &mut R,
    version: u16,
) -> Result<Option<BlockHeader>, DryIceError> {
    // Validate the version even on clean EOF.
    if !matches!(version, 1 | 2) {
        return Err(DryIceError::UnsupportedFormatVersion {
            version: u32::from(version),
        });
    }
    let mut buf = [0u8; V2_BLOCK_HEADER_SIZE];
    loop {
        match reader.read(&mut buf[..1]).await {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {},
            Err(e) => return Err(DryIceError::Io(e)),
        }
    }
    reader
        .read_exact(&mut buf[1..format::block_header_size(version)])
        .await
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                DryIceError::CorruptBlockHeader {
                    message: "truncated block header",
                }
            } else {
                DryIceError::Io(e)
            }
        })?;
    format::parse_block_header(&buf[..format::block_header_size(version)], version).map(Some)
}
