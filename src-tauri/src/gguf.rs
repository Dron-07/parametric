use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

pub fn is_adapter(path: &Path) -> bool {
    File::open(path)
        .and_then(|file| read_adapter(&mut BufReader::new(file)))
        .unwrap_or(false)
}

#[derive(Default)]
pub struct Metadata {
    pub chat_template: Option<String>,
    pub max_ctx: Option<u64>,
    pub(crate) kv_elements_per_token: Option<KvElements>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KvElements {
    pub key: u64,
    pub value: u64,
}

pub fn metadata(path: &Path) -> io::Result<Metadata> {
    read_metadata(&mut BufReader::new(File::open(path)?))
}

fn bytes<const N: usize>(reader: &mut impl Read) -> io::Result<[u8; N]> {
    let mut buffer = [0; N];
    reader.read_exact(&mut buffer)?;
    Ok(buffer)
}

fn u32_le(reader: &mut impl Read) -> io::Result<u32> {
    Ok(u32::from_le_bytes(bytes(reader)?))
}

fn u64_le(reader: &mut impl Read) -> io::Result<u64> {
    Ok(u64::from_le_bytes(bytes(reader)?))
}

fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}

fn skip(reader: &mut impl Seek, len: u64) -> io::Result<()> {
    reader.seek_relative(i64::try_from(len).map_err(|_| invalid())?)
}

fn string_is<const N: usize>(reader: &mut (impl Read + Seek), expected: &[u8; N]) -> io::Result<bool> {
    let len = u64_le(reader)?;
    if len == N as u64 {
        return Ok(&bytes::<N>(reader)? == expected);
    }
    skip(reader, len)?;
    Ok(false)
}

fn value_width(kind: u32) -> Option<u64> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn skip_value(reader: &mut (impl Read + Seek), kind: u32, depth: u8) -> io::Result<()> {
    match kind {
        8 => {
            let len = u64_le(reader)?;
            skip(reader, len)
        }
        9 if depth < 64 => {
            let element = u32_le(reader)?;
            let len = u64_le(reader)?;
            if let Some(width) = value_width(element) {
                return skip(reader, len.checked_mul(width).ok_or_else(invalid)?);
            }
            if !matches!(element, 8 | 9) {
                return Err(invalid());
            }
            for _ in 0..len {
                skip_value(reader, element, depth + 1)?;
            }
            Ok(())
        }
        _ => skip(reader, value_width(kind).ok_or_else(invalid)?),
    }
}

fn kv_count(reader: &mut impl Read) -> io::Result<u64> {
    if &bytes::<4>(reader)? != b"GGUF" || !matches!(u32_le(reader)?, 2 | 3) {
        return Ok(0);
    }
    let _tensor_count = u64_le(reader)?;
    u64_le(reader)
}

fn read_adapter(reader: &mut (impl Read + Seek)) -> io::Result<bool> {
    for _ in 0..kv_count(reader)?.min(64) {
        let is_type = string_is(reader, b"general.type")?;
        let kind = u32_le(reader)?;
        if is_type {
            return if kind == 8 {
                string_is(reader, b"adapter")
            } else {
                Ok(false)
            };
        }
        skip_value(reader, kind, 0)?;
    }
    Ok(false)
}

fn read_string(reader: &mut impl Read) -> io::Result<String> {
    let len = u64_le(reader)?;
    let mut value = String::new();
    if reader.take(len).read_to_string(&mut value)? as u64 != len {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    }
    Ok(value)
}

fn read_unsigned(reader: &mut (impl Read + Seek), kind: u32) -> io::Result<Option<u64>> {
    Ok(match kind {
        0 => Some(u64::from(bytes::<1>(reader)?[0])),
        1 => u64::try_from(i8::from_le_bytes(bytes(reader)?)).ok(),
        2 => Some(u64::from(u16::from_le_bytes(bytes(reader)?))),
        3 => u64::try_from(i16::from_le_bytes(bytes(reader)?)).ok(),
        4 => Some(u64::from(u32_le(reader)?)),
        5 => u64::try_from(i32::from_le_bytes(bytes(reader)?)).ok(),
        10 => Some(u64_le(reader)?),
        11 => u64::try_from(i64::from_le_bytes(bytes(reader)?)).ok(),
        _ => {
            skip_value(reader, kind, 0)?;
            None
        }
    })
}

fn read_kv_elements(
    reader: &mut (impl Read + Seek),
    architecture: &str,
    fields: &HashMap<String, (u32, u64)>,
) -> Option<KvElements> {
    let field = |suffix: &str| fields.get(&format!("{architecture}.{suffix}")).copied();
    let mut scalar = |(kind, offset): (u32, u64)| {
        reader.seek(SeekFrom::Start(offset)).ok()?;
        read_unsigned(reader, kind).ok()?.filter(|&value| value > 0)
    };
    let blocks = scalar(field("block_count")?)?;
    let interval =
        field("full_attention_interval").or_else(|| field("attention.full_attention_interval"));
    let attention_layers = match interval {
        Some(entry) => blocks / scalar(entry)?,
        None => blocks,
    };
    let mut head_lengths = [None, None];
    for (length, suffix) in head_lengths
        .iter_mut()
        .zip(["attention.key_length", "attention.value_length"])
    {
        if let Some(entry) = field(suffix) {
            *length = Some(scalar(entry)?);
        }
    }
    if head_lengths.contains(&None) {
        let embedding = scalar(field("embedding_length")?)?;
        let heads = scalar(field("attention.head_count")?)?;
        if embedding % heads != 0 {
            return None;
        }
        for length in &mut head_lengths {
            length.get_or_insert(embedding / heads);
        }
    }

    let (kind, offset) = field("attention.head_count_kv")?;
    reader.seek(SeekFrom::Start(offset)).ok()?;
    let total_heads = if kind == 9 {
        // Per-layer counts already describe which layers have KV heads.
        let element_kind = u32_le(reader).ok()?;
        if !matches!(element_kind, 0..=5 | 10 | 11) {
            return None;
        }
        let len = u64_le(reader).ok()?;
        let mut sum = 0u64;
        for _ in 0..len {
            sum = sum.checked_add(read_unsigned(reader, element_kind).ok()??)?;
        }
        sum
    } else {
        let heads = read_unsigned(reader, kind).ok()??;
        heads.checked_mul(attention_layers)?
    };
    if total_heads == 0 {
        return None;
    }
    Some(KvElements {
        key: total_heads.checked_mul(head_lengths[0]?)?,
        value: total_heads.checked_mul(head_lengths[1]?)?,
    })
}

fn read_metadata(reader: &mut (impl Read + Seek)) -> io::Result<Metadata> {
    const MAX_KEY_LEN: u64 = 65_535;
    let mut metadata = Metadata::default();
    let mut architecture = None;
    let mut fields = HashMap::new();
    for _ in 0..kv_count(reader)? {
        let len = u64_le(reader)?;
        let key = if len <= MAX_KEY_LEN {
            let mut key = vec![0; len as usize];
            reader.read_exact(&mut key)?;
            String::from_utf8(key).unwrap_or_default()
        } else {
            skip(reader, len)?;
            String::new()
        };
        let kind = u32_le(reader)?;
        if key == "general.architecture" && kind == 8 {
            architecture = Some(read_string(reader)?);
        } else if key == "tokenizer.chat_template" && kind == 8 && metadata.chat_template.is_none() {
            metadata.chat_template = Some(read_string(reader)?);
        } else if key.ends_with(".context_length") && metadata.max_ctx.is_none() {
            metadata.max_ctx = read_unsigned(reader, kind)?;
        } else {
            if matches!(
                key.split_once('.').map(|(_, suffix)| suffix),
                Some(
                    "block_count" | "embedding_length" | "attention.head_count"
                        | "attention.head_count_kv" | "attention.key_length"
                        | "attention.value_length" | "full_attention_interval"
                        | "attention.full_attention_interval"
                )
            ) {
                fields.insert(key, (kind, reader.stream_position()?));
            }
            skip_value(reader, kind, 0)?;
        }
    }
    // GGUF metadata can list architecture-specific fields before general.architecture.
    if let Some(architecture) = architecture {
        let end = reader.stream_position()?;
        metadata.kv_elements_per_token = read_kv_elements(reader, &architecture, &fields);
        reader.seek(SeekFrom::Start(end))?;
    }
    Ok(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_string(buf: &mut Vec<u8>, value: &[u8]) {
        buf.extend((value.len() as u64).to_le_bytes());
        buf.extend(value);
    }

    #[test]
    fn detects_adapter_after_string_array() {
        let mut buf = b"GGUF".to_vec();
        buf.extend(3u32.to_le_bytes());
        buf.extend(0u64.to_le_bytes());
        buf.extend(2u64.to_le_bytes());
        push_string(&mut buf, b"other");
        buf.extend(9u32.to_le_bytes());
        buf.extend(8u32.to_le_bytes());
        buf.extend(1u64.to_le_bytes());
        push_string(&mut buf, b"ignored");
        push_string(&mut buf, b"general.type");
        buf.extend(8u32.to_le_bytes());
        push_string(&mut buf, b"adapter");
        assert!(read_adapter(&mut io::Cursor::new(&buf)).unwrap());

        assert!(read_adapter(&mut io::Cursor::new(&buf[..buf.len() - 1])).is_err());
        let offset = buf.len() - 7;
        buf[offset..].copy_from_slice(b"unknown");
        assert!(!read_adapter(&mut io::Cursor::new(&buf)).unwrap());
    }

    #[test]
    fn reads_template_and_context_length_after_array() {
        let mut buf = b"GGUF".to_vec();
        buf.extend(3u32.to_le_bytes());
        buf.extend(0u64.to_le_bytes());
        buf.extend(3u64.to_le_bytes());
        push_string(&mut buf, b"tokenizer.ggml.tokens");
        buf.extend(9u32.to_le_bytes());
        buf.extend(8u32.to_le_bytes());
        buf.extend(1u64.to_le_bytes());
        push_string(&mut buf, b"ignored");
        let array_end = buf.len();
        push_string(&mut buf, b"tokenizer.chat_template");
        buf.extend(8u32.to_le_bytes());
        push_string(&mut buf, b"<think>");
        let template_end = buf.len();
        push_string(&mut buf, b"qwen3.context_length");
        buf.extend(4u32.to_le_bytes());
        buf.extend(131072u32.to_le_bytes());
        let metadata_end = buf.len();
        buf.extend(b"unread");

        let mut reader = io::Cursor::new(&buf);
        let metadata = read_metadata(&mut reader).unwrap();
        assert_eq!(metadata.chat_template.as_deref(), Some("<think>"));
        assert_eq!(metadata.max_ctx, Some(131072));
        assert_eq!(reader.position(), metadata_end as u64);

        buf[16..24].copy_from_slice(&2u64.to_le_bytes());
        let mut reader = io::Cursor::new(&buf);
        let metadata = read_metadata(&mut reader).unwrap();
        assert_eq!(metadata.chat_template.as_deref(), Some("<think>"));
        assert_eq!(metadata.max_ctx, None);
        assert_eq!(reader.position(), template_end as u64);

        buf[16..24].copy_from_slice(&1u64.to_le_bytes());
        let mut reader = io::Cursor::new(&buf);
        let metadata = read_metadata(&mut reader).unwrap();
        assert_eq!(metadata.chat_template, None);
        assert_eq!(metadata.max_ctx, None);
        assert_eq!(reader.position(), array_end as u64);
    }

    fn qwen_metadata(numbers: &[(&str, u32)], layer_heads: Option<&[u32]>) -> Metadata {
        let mut buf = b"GGUF".to_vec();
        buf.extend(3u32.to_le_bytes());
        buf.extend(0u64.to_le_bytes());
        let count = numbers.len() as u64 + 4 + layer_heads.is_some() as u64;
        buf.extend(count.to_le_bytes());
        push_string(&mut buf, b"tokenizer.chat_template");
        buf.extend(8u32.to_le_bytes());
        push_string(&mut buf, b"<think>");
        for (key, value) in [
            ("other.attention.head_count_kv", 99),
            ("qwen.context_length", 131072),
        ]
        .into_iter()
        .chain(numbers.iter().copied())
        {
            push_string(&mut buf, key.as_bytes());
            buf.extend(4u32.to_le_bytes());
            buf.extend(value.to_le_bytes());
        }
        if let Some(heads) = layer_heads {
            push_string(&mut buf, b"qwen.attention.head_count_kv");
            buf.extend(9u32.to_le_bytes());
            buf.extend(4u32.to_le_bytes());
            buf.extend((heads.len() as u64).to_le_bytes());
            for count in heads {
                buf.extend(count.to_le_bytes());
            }
        }
        push_string(&mut buf, b"general.architecture");
        buf.extend(8u32.to_le_bytes());
        push_string(&mut buf, b"qwen");
        read_metadata(&mut io::Cursor::new(buf)).unwrap()
    }

    #[test]
    fn reads_grouped_query_kv_dimensions_for_the_model_architecture() {
        let metadata = qwen_metadata(
            &[
                ("qwen.block_count", 32),
                ("qwen.attention.head_count", 32),
                ("qwen.attention.head_count_kv", 8),
                ("qwen.attention.key_length", 128),
                ("qwen.attention.value_length", 64),
            ],
            None,
        );
        assert_eq!(metadata.max_ctx, Some(131072));
        assert_eq!(metadata.chat_template.as_deref(), Some("<think>"));
        assert_eq!(
            metadata.kv_elements_per_token,
            Some(KvElements {
                key: 32768,
                value: 16384
            })
        );
    }

    #[test]
    fn sums_per_layer_kv_heads_with_missing_lengths() {
        let metadata = qwen_metadata(
            &[
                ("qwen.block_count", 4),
                ("qwen.full_attention_interval", 2),
                ("qwen.embedding_length", 4096),
                ("qwen.attention.head_count", 32),
            ],
            Some(&[0, 4, 0, 8]),
        );
        assert_eq!(
            metadata.kv_elements_per_token,
            Some(KvElements {
                key: 1536,
                value: 1536
            })
        );
    }

    #[test]
    fn uses_the_full_attention_interval_and_only_falls_back_for_missing_lengths() {
        let metadata = qwen_metadata(
            &[
                ("qwen.block_count", 32),
                ("qwen.attention.full_attention_interval", 4),
                ("qwen.embedding_length", 4096),
                ("qwen.attention.head_count", 32),
                ("qwen.attention.head_count_kv", 8),
                ("qwen.attention.value_length", 64),
            ],
            None,
        );
        assert_eq!(
            metadata.kv_elements_per_token,
            Some(KvElements {
                key: 8192,
                value: 4096
            })
        );
    }

    #[test]
    fn leaves_kv_dimensions_unknown_without_required_fields() {
        let metadata = qwen_metadata(
            &[
                ("qwen.block_count", 32),
                ("qwen.attention.head_count_kv", 8),
                ("qwen.attention.value_length", 64),
            ],
            None,
        );
        assert_eq!(metadata.kv_elements_per_token, None);
    }
}
