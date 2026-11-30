/// Packs `indices` into a 64-bit `LongArray` (`Vec<i64>`) using either:
/// - **Padded** (`padded = true`, Java 1.16+): `floor(64 / bits)` values per `u64`, never crossing word boundaries.
/// - **Unpadded** (`padded = false`, Java 1.13–1.15): continuous bitstream where values can straddle two consecutive `u64` words.
pub fn pack_bit_indices(
    indices: &[u16],
    palette_len: usize,
    min_bits: usize,
    padded: bool,
) -> Vec<i64> {
    if palette_len <= 1 || indices.is_empty() {
        return Vec::new();
    }
    let bits = (palette_len.next_power_of_two().trailing_zeros() as usize).max(min_bits);
    let mask = (1u64 << bits) - 1;

    if padded {
        let values_per_long = 64 / bits;
        let num_longs = indices.len().div_ceil(values_per_long);
        let mut out = vec![0u64; num_longs];
        for (i, &val) in indices.iter().enumerate() {
            let long_idx = i / values_per_long;
            let bit_off = (i % values_per_long) * bits;
            out[long_idx] |= ((val as u64) & mask) << bit_off;
        }
        out.into_iter().map(|w| w as i64).collect()
    } else {
        let total_bits = indices.len() * bits;
        let num_longs = total_bits.div_ceil(64);
        let mut out = vec![0u64; num_longs];
        for (i, &val) in indices.iter().enumerate() {
            let v = (val as u64) & mask;
            let start_bit = i * bits;
            let start_long = start_bit >> 6;
            let end_long = ((i + 1) * bits - 1) >> 6;
            let bit_off = start_bit & 63;
            out[start_long] |= v << bit_off;
            if end_long != start_long {
                let low_bits = 64 - bit_off;
                out[end_long] |= v >> low_bits;
            }
        }
        out.into_iter().map(|w| w as i64).collect()
    }
}

#[inline]
fn infer_bit_width(
    data_len: usize,
    count: usize,
    palette_len: usize,
    min_bits: usize,
    padded: bool,
) -> usize {
    let mut bits = (palette_len.next_power_of_two().trailing_zeros() as usize).max(min_bits);
    if padded {
        let expected = count.div_ceil(64 / bits);
        if data_len != expected {
            for candidate_b in min_bits..=15 {
                if count.div_ceil(64 / candidate_b) == data_len {
                    bits = candidate_b;
                    break;
                }
            }
        }
    } else {
        let expected = (count * bits).div_ceil(64);
        if data_len != expected && (data_len * 64).is_multiple_of(count) {
            let inferred = (data_len * 64) / count;
            if (min_bits..=15).contains(&inferred) {
                bits = inferred;
            }
        }
    }
    bits
}

/// Unpacks `count` palette indices from a 64-bit `LongArray` (`data`) supporting both
/// padded (1.16+) and unpadded (1.13–1.15) bit packing.
pub fn unpack_bit_indices(
    data: &[i64],
    count: usize,
    palette_len: usize,
    min_bits: usize,
    padded: bool,
) -> Vec<u16> {
    let mut out = vec![0u16; count];
    unpack_bit_indices_into(data, &mut out, palette_len, min_bits, padded);
    out
}

/// Unpacks `out.len()` palette indices directly into `out` without heap allocation.
pub(crate) fn unpack_bit_indices_into(
    data: &[i64],
    out: &mut [u16],
    palette_len: usize,
    min_bits: usize,
    padded: bool,
) {
    let count = out.len();
    if palette_len <= 1 || data.is_empty() {
        out.fill(0);
        return;
    }
    let bits = infer_bit_width(data.len(), count, palette_len, min_bits, padded);
    let max_idx = (palette_len - 1) as u16;
    let mask = (1u64 << bits) - 1;

    if padded {
        let values_per_long = 64 / bits;
        let mut cell_i = 0usize;
        for &word_i64 in data {
            let mut word = word_i64 as u64;
            let limit = (cell_i + values_per_long).min(count);
            while cell_i < limit {
                out[cell_i] = ((word & mask) as u16).min(max_idx);
                word >>= bits;
                cell_i += 1;
            }
            if cell_i >= count {
                break;
            }
        }
        if cell_i < count {
            out[cell_i..].fill(0);
        }
    } else {
        for (i, slot) in out.iter_mut().enumerate() {
            let start_bit = i * bits;
            let start_long = start_bit >> 6;
            let end_long = ((i + 1) * bits - 1) >> 6;
            let bit_off = start_bit & 63;
            let Some(&w0) = data.get(start_long) else {
                *slot = 0;
                continue;
            };
            let raw = if start_long == end_long {
                ((w0 as u64) >> bit_off) & mask
            } else {
                let w1 = data.get(end_long).copied().unwrap_or(0) as u64;
                let low_bits = 64 - bit_off;
                (((w0 as u64) >> bit_off) | (w1 << low_bits)) & mask
            };
            *slot = (raw as u16).min(max_idx);
        }
    }
}

/// Fused single-pass bit-unpack + palette remap directly into `dest_indices` (`len == 4096`),
/// returning the total `non_air_count` without allocating an intermediate `Vec<u16>`.
pub(crate) fn unpack_and_remap_section(
    data: &[i64],
    pal_remap: &[u16],
    dest_indices: &mut [u16],
    palette_len: usize,
    padded: bool,
) -> u16 {
    if palette_len <= 1 || data.is_empty() {
        return 0;
    }
    let count = dest_indices.len();
    let bits = infer_bit_width(data.len(), count, palette_len, 4, padded);
    let max_idx = palette_len - 1;
    let mask = (1u64 << bits) - 1;
    let mut non_air = 0u16;

    if padded {
        let values_per_long = 64 / bits;
        let mut cell_i = 0usize;
        for &word_i64 in data {
            let mut word = word_i64 as u64;
            let limit = (cell_i + values_per_long).min(count);
            while cell_i < limit {
                let raw_idx = ((word & mask) as usize).min(max_idx);
                word >>= bits;
                let mapped = pal_remap[raw_idx];
                if mapped != 0 {
                    dest_indices[cell_i] = mapped;
                    non_air = non_air.saturating_add(1);
                }
                cell_i += 1;
            }
            if cell_i >= count {
                break;
            }
        }
    } else {
        for (i, slot) in dest_indices.iter_mut().enumerate() {
            let start_bit = i * bits;
            let start_long = start_bit >> 6;
            let end_long = ((i + 1) * bits - 1) >> 6;
            let bit_off = start_bit & 63;
            let Some(&w0) = data.get(start_long) else {
                break;
            };
            let raw = if start_long == end_long {
                ((w0 as u64) >> bit_off) & mask
            } else {
                let w1 = data.get(end_long).copied().unwrap_or(0) as u64;
                let low_bits = 64 - bit_off;
                (((w0 as u64) >> bit_off) | (w1 << low_bits)) & mask
            };
            let mapped = pal_remap[(raw as usize).min(max_idx)];
            if mapped != 0 {
                *slot = mapped;
                non_air = non_air.saturating_add(1);
            }
        }
    }
    non_air
}
