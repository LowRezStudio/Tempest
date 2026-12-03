//! Changes to the game's compiled shaders, made on the bytecode: the game
//! ships no shader sources, so a new look is an existing shader with a
//! stage added after it.
//!
//! A pixel shader's colour output is redirected to a spare temporary
//! register, the stage works on that register, and the result is written to
//! the output. Direct3D 9 (`ps_3_0` tokens) and Direct3D 11 (`DXBC` with a
//! `SHEX` program, checksum recomputed) each have their own writer.
//!
//! References: d3d9types.h (`D3DSHADER_INSTRUCTION_OPCODE_TYPE`, parameter
//! tokens), d3d11TokenizedProgramFormat.hpp.

/// What is done to the colour a pixel shader outputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    /// Multiply red, green and blue.
    Tint([f32; 3]),
    /// Replace red, green and blue.
    Solid([f32; 3]),
}

// ----- Direct3D 9, shader model 3 -------------------------------------------------------

mod sm3 {
    pub const END: u32 = 0x0000_ffff;
    pub const COMMENT: u32 = 0xfffe;
    pub const MOV: u32 = 1;
    pub const MUL: u32 = 5;
    pub const DCL: u32 = 31;
    pub const DEF: u32 = 81;
    pub const DEFI: u32 = 82;
    pub const DEFB: u32 = 83;
    pub const TEMP: u32 = 0;
    pub const CONST: u32 = 2;
    pub const COLOROUT: u32 = 8;

    /// The register type of a parameter token.
    pub fn ty(t: u32) -> u32 {
        ((t >> 28) & 7) | ((t >> 8) & 0x18)
    }
}

/// A `ps_3_0` shader with `stage` applied to its `oC0`.
pub fn stage_sm3(code: &[u8], stage: Stage) -> Result<Vec<u8>, String> {
    if !code.len().is_multiple_of(4) {
        return Err("the bytecode is not whole tokens".into());
    }
    let mut d: Vec<u32> = code.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    if d.first() != Some(&0xffff_0300) {
        return Err("not a ps_3_0 shader".into());
    }
    // The parameter tokens (registers), the first instruction and the end.
    let mut params: Vec<usize> = Vec::new();
    let (mut first, mut end) = (None, None);
    let mut at = 1;
    while at < d.len() {
        let t = d[at];
        if t == sm3::END {
            end = Some(at);
            break;
        }
        if t & 0xffff == sm3::COMMENT {
            at += 1 + ((t >> 16) & 0x7fff) as usize;
            continue;
        }
        first.get_or_insert(at);
        let n = ((t >> 24) & 0xf) as usize;
        let registers = match t & 0xffff {
            sm3::DEF | sm3::DEFI | sm3::DEFB => at + 1..at + 2,
            sm3::DCL => at + 2..at + 3,
            _ => at + 1..at + 1 + n,
        };
        params.extend(registers.filter(|&k| k < d.len() && d[k] & 0x8000_0000 != 0));
        at += 1 + n;
    }
    let (first, end) = (first.ok_or("the shader has no instructions")?, end.ok_or("the shader has no end token")?);
    let highest = |ty: u32| params.iter().filter(|&&k| sm3::ty(d[k]) == ty).map(|&k| d[k] & 0x7ff).max();
    let outputs: Vec<usize> = params.iter().copied().filter(|&k| sm3::ty(d[k]) == sm3::COLOROUT && d[k] & 0x7ff == 0).collect();
    if outputs.is_empty() {
        return Err("the shader does not write oC0".into());
    }
    let temp = highest(sm3::TEMP).map_or(0, |r| r + 1);
    let constant = highest(sm3::CONST).map_or(0, |r| r + 1);
    if temp >= 32 || constant >= 224 {
        return Err("the shader has no spare register".into());
    }
    for k in outputs {
        // Type bits (28..30 and 11..12) and number cleared: a temporary.
        d[k] = d[k] & !(0x7000_0000 | 0x1800 | 0x7ff) | temp;
    }
    let (rgb, tail) = match stage {
        Stage::Tint(c) => (c, vec![0x0300_0000 | sm3::MUL, 0x8007_0000 | temp, 0x80e4_0000 | temp, 0xa0e4_0000 | constant]),
        Stage::Solid(c) => (c, vec![0x0200_0000 | sm3::MOV, 0x8007_0000 | temp, 0xa0e4_0000 | constant]),
    };
    let def = [0x0500_0000 | sm3::DEF, 0xa00f_0000 | constant, rgb[0].to_bits(), rgb[1].to_bits(), rgb[2].to_bits(), 1f32.to_bits()];
    let mut out = Vec::with_capacity(d.len() + 16);
    out.extend_from_slice(&d[..first]);
    out.extend_from_slice(&def);
    out.extend_from_slice(&d[first..end]);
    out.extend_from_slice(&tail);
    // mov oC0, r<temp>
    out.extend_from_slice(&[0x0200_0000 | sm3::MOV, 0x800f_0800, 0x80e4_0000 | temp]);
    out.extend_from_slice(&d[end..]);
    Ok(out.iter().flat_map(|t| t.to_le_bytes()).collect())
}

/// Instructions of a shader model 3 shader (what `FShader::NumInstructions` counts): everything but comments, declarations and definitions.
pub fn instructions_sm3(code: &[u8]) -> u32 {
    let d: Vec<u32> = code.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let (mut at, mut n) = (1, 0);
    while at < d.len() && d[at] != sm3::END {
        let t = d[at];
        if t & 0xffff == sm3::COMMENT {
            at += 1 + ((t >> 16) & 0x7fff) as usize;
            continue;
        }
        if !matches!(t & 0xffff, sm3::DEF | sm3::DEFI | sm3::DEFB | sm3::DCL) {
            n += 1;
        }
        at += 1 + ((t >> 24) & 0xf) as usize;
    }
    n
}

// ----- Direct3D 11, shader model 5 ------------------------------------------------------

mod sm5 {
    pub const CUSTOMDATA: u32 = 53;
    pub const MOV: u32 = 54;
    pub const MUL: u32 = 56;
    pub const RET: u32 = 62;
    pub const RETC: u32 = 63;
    pub const DCL_OUTPUT: u32 = 101;
    pub const DCL_TEMPS: u32 = 104;
    pub const TEMP: u32 = 0;
    pub const OUTPUT: u32 = 2;
    pub const IMMEDIATE32: u32 = 4;
    pub const IMMEDIATE64: u32 = 5;

    pub fn is_declaration(op: u32) -> bool {
        (88..=106).contains(&op) || (143..=162).contains(&op) || op == CUSTOMDATA
    }

    /// An operand at `at`: where the next token is, appending `(operand token, index token)` of every `o0` in it.
    pub fn operand(d: &[u32], mut at: usize, found: &mut Vec<(usize, usize)>) -> Result<usize, String> {
        let start = at;
        let t = *d.get(at).ok_or("an operand out of range")?;
        at += 1;
        let mut ext = t & 0x8000_0000 != 0;
        while ext {
            ext = d.get(at).ok_or("an operand out of range")? & 0x8000_0000 != 0;
            at += 1;
        }
        let ty = (t >> 12) & 0xff;
        let components = match t & 3 {
            0 => 0,
            1 => 1,
            2 => 4,
            _ => return Err("an operand with N components".into()),
        };
        match ty {
            IMMEDIATE32 => at += components.max(1),
            IMMEDIATE64 => at += components.max(1) * 2,
            _ => {}
        }
        let dims = ((t >> 20) & 3) as usize;
        for k in 0..dims {
            match (t >> (22 + 3 * k)) & 7 {
                0 => {
                    if ty == OUTPUT && dims == 1 && d.get(at) == Some(&0) {
                        found.push((start, at));
                    }
                    at += 1;
                }
                1 => at += 2,
                2 => at = operand(d, at, found)?,
                3 => at = operand(d, at + 1, found)?,
                r => return Err(format!("operand index representation {r}")),
            }
        }
        Ok(at)
    }
}

/// The checksum of a `DXBC` container (over everything after it): MD5's
/// rounds with the container's own padding.
pub fn dxbc_checksum(blob: &[u8]) -> [u8; 16] {
    let data = &blob[20..];
    let mut state = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let full = data.len() / 64 * 64;
    for block in data[..full].chunks_exact(64) {
        md5_block(&mut state, block);
    }
    let rest = &data[full..];
    let bits = (data.len() as u32).wrapping_mul(8);
    let mut block = [0u8; 64];
    if rest.len() >= 56 {
        block[..rest.len()].copy_from_slice(rest);
        block[rest.len()] = 0x80;
        md5_block(&mut state, &block);
        block = [0u8; 64];
        block[..4].copy_from_slice(&bits.to_le_bytes());
    } else {
        block[..4].copy_from_slice(&bits.to_le_bytes());
        block[4..4 + rest.len()].copy_from_slice(rest);
        block[4 + rest.len()] = 0x80;
    }
    block[60..].copy_from_slice(&((bits >> 2) | 1).to_le_bytes());
    md5_block(&mut state, &block);
    let mut out = [0u8; 16];
    for (k, s) in state.iter().enumerate() {
        out[4 * k..4 * k + 4].copy_from_slice(&s.to_le_bytes());
    }
    out
}

fn md5_block(state: &mut [u32; 4], block: &[u8]) {
    const S: [u32; 64] = [7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21];
    let m: Vec<u32> = block.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let [mut a, mut b, mut c, mut d] = *state;
    for (i, shift) in S.iter().enumerate() {
        let (f, g) = match i / 16 {
            0 => ((b & c) | (!b & d), i),
            1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
            2 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), (7 * i) % 16),
        };
        let k = ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32;
        let f = f.wrapping_add(a).wrapping_add(k).wrapping_add(m[g]);
        a = d;
        d = c;
        c = b;
        b = b.wrapping_add(f.rotate_left(*shift));
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
}

/// A Direct3D 11 pixel shader (`DXBC`) with `stage` applied to its `o0`.
pub fn stage_sm5(blob: &[u8], stage: Stage) -> Result<Vec<u8>, String> {
    let u = |o: usize| blob.get(o..o + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])).ok_or("a truncated container");
    if blob.get(..4) != Some(b"DXBC") {
        return Err("not a DXBC container".into());
    }
    let count = u(28)? as usize;
    let mut chunks: Vec<(usize, usize)> = Vec::new();
    for k in 0..count {
        let at = u(32 + 4 * k)? as usize;
        chunks.push((at, u(at + 4)? as usize));
    }
    let code = chunks.iter().position(|&(at, _)| matches!(blob.get(at..at + 4), Some(b"SHEX") | Some(b"SHDR"))).ok_or("no SHEX chunk")?;
    let (code_at, code_size) = chunks[code];
    let body = blob.get(code_at + 8..code_at + 8 + code_size).ok_or("a chunk out of range")?;
    let d: Vec<u32> = body.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    if d.first().map(|v| v >> 16) != Some(0) {
        return Err("not a pixel shader".into());
    }
    let len = (*d.get(1).ok_or("an empty program")? as usize).min(d.len());
    // The instructions: (start, length, opcode).
    let mut ins: Vec<(usize, usize, u32)> = Vec::new();
    let mut at = 2;
    while at < len {
        let t = d[at];
        let op = t & 0x7ff;
        let n = if op == sm5::CUSTOMDATA { *d.get(at + 1).ok_or("custom data out of range")? as usize } else { ((t >> 24) & 0x7f) as usize };
        if n == 0 || at + n > len {
            return Err(format!("instruction {op} has a bad length"));
        }
        ins.push((at, n, op));
        at += n;
    }
    if ins.iter().any(|i| i.2 == sm5::RETC) {
        return Err("the shader returns conditionally (not handled)".into());
    }
    let mut d = d;
    let temps = ins.iter().find(|i| i.2 == sm5::DCL_TEMPS).map(|i| i.0 + 1);
    let temp = temps.map_or(0, |k| d[k]);
    let mut mask = 0u32;
    let mut outputs: Vec<(usize, usize)> = Vec::new();
    for &(start, n, op) in &ins {
        if op == sm5::CUSTOMDATA {
            continue;
        }
        let mut k = start + 1;
        let mut ext = d[start] & 0x8000_0000 != 0;
        while ext {
            ext = d[k] & 0x8000_0000 != 0;
            k += 1;
        }
        if op == sm5::DCL_OUTPUT {
            let mut found = Vec::new();
            sm5::operand(&d, k, &mut found)?;
            if !found.is_empty() {
                mask = (d[k] >> 4) & 0xf;
            }
        } else if !sm5::is_declaration(op) {
            while k < start + n {
                k = sm5::operand(&d[..start + n], k, &mut outputs)?;
            }
        }
    }
    if outputs.is_empty() || mask == 0 {
        return Err("the shader does not write o0".into());
    }
    for (token, index) in outputs {
        d[token] = d[token] & !(0xff << 12) | sm5::TEMP << 12;
        d[index] = temp;
    }
    // 4 components, a register index: a destination with a write mask, a source with a swizzle.
    let dst = |ty: u32, mask: u32, reg: u32| [2 | mask << 4 | ty << 12 | 1 << 20, reg];
    let src = |swizzle: u32, reg: u32| [2 | 1 << 2 | swizzle << 4 | sm5::TEMP << 12 | 1 << 20, reg];
    let literal = |c: [f32; 3]| [2 | sm5::IMMEDIATE32 << 12, c[0].to_bits(), c[1].to_bits(), c[2].to_bits(), 0];
    let mut tail: Vec<u32> = Vec::new();
    match stage {
        Stage::Tint(c) => {
            tail.push(sm5::MUL | 10 << 24);
            tail.extend(dst(sm5::TEMP, 7, temp));
            tail.extend(src(0x24, temp));
            tail.extend(literal(c));
        }
        Stage::Solid(c) => {
            tail.push(sm5::MOV | 8 << 24);
            tail.extend(dst(sm5::TEMP, 7, temp));
            tail.extend(literal(c));
        }
    }
    tail.push(sm5::MOV | 5 << 24);
    tail.extend(dst(sm5::OUTPUT, mask, 0));
    tail.extend(src(0xe4, temp));
    let mut out: Vec<u32> = Vec::with_capacity(d.len() + 32);
    let mut declared = temps.is_some();
    let mut copied = 2;
    out.extend_from_slice(&d[..2]);
    for &(start, n, op) in &ins {
        if let Some(k) = temps.filter(|&k| k == start + 1) {
            d[k] = temp + 1;
        }
        if !declared && !sm5::is_declaration(op) {
            // dcl_temps 1
            out.extend_from_slice(&[sm5::DCL_TEMPS | 2 << 24, 1]);
            declared = true;
        }
        if op == sm5::RET {
            out.extend_from_slice(&tail);
        }
        out.extend_from_slice(&d[start..start + n]);
        copied = start + n;
    }
    out.extend_from_slice(&d[copied..]);
    out[1] = (out.len() - (d.len() - len)) as u32;
    let new_body: Vec<u8> = out.iter().flat_map(|t| t.to_le_bytes()).collect();
    let grown = new_body.len() - code_size;
    let mut res = Vec::with_capacity(blob.len() + grown);
    res.extend_from_slice(&blob[..code_at + 4]);
    res.extend_from_slice(&(new_body.len() as u32).to_le_bytes());
    res.extend_from_slice(&new_body);
    res.extend_from_slice(&blob[code_at + 8 + code_size..]);
    let total = res.len() as u32;
    res[24..28].copy_from_slice(&total.to_le_bytes());
    for (k, &(at, _)) in chunks.iter().enumerate() {
        if at > code_at {
            res[32 + 4 * k..36 + 4 * k].copy_from_slice(&((at + grown) as u32).to_le_bytes());
        }
    }
    let sum = dxbc_checksum(&res);
    res[4..20].copy_from_slice(&sum);
    Ok(res)
}

/// Instructions of a shader model 5 shader, declarations aside.
pub fn instructions_sm5(blob: &[u8]) -> u32 {
    crate::dxbc::Shader::parse(blob).map(|s| s.instructions.iter().filter(|i| !sm5::is_declaration(i.opcode)).count() as u32).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sm3_output_goes_through_a_temporary() {
        // ps_3_0; mov oC0, c0; end
        let code: Vec<u8> = [0xffff_0300u32, 0x0200_0001, 0x800f_0800, 0xa0e4_0000, 0x0000_ffff].iter().flat_map(|t| t.to_le_bytes()).collect();
        let out = stage_sm3(&code, Stage::Tint([1.0, 0.5, 0.25])).unwrap();
        let d: Vec<u32> = out.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert_eq!(d[1..3], [0x0500_0051, 0xa00f_0001]);
        assert_eq!(d[5], 0.25f32.to_bits());
        // mov r0, c0; mul r0.xyz, r0, c1; mov oC0, r0; end
        assert_eq!(d[7..], [0x0200_0001, 0x800f_0000, 0xa0e4_0000, 0x0300_0005, 0x8007_0000, 0x80e4_0000, 0xa0e4_0001, 0x0200_0001, 0x800f_0800, 0x80e4_0000, 0x0000_ffff]);
        assert_eq!(instructions_sm3(&out), 3);
        let sh = crate::d3d9::Shader::parse(&out).unwrap();
        sh.check().unwrap();
    }
}

#[cfg(test)]
mod game {
    use super::*;
    use crate::shadercache::{open_storages, package_caches};
    use std::path::Path;

    /// Over a package of the game (`TEMPEST_PKG`): the checksum agrees with
    /// every shader model 5 blob, and every base pass pixel shader takes a
    /// stage and still parses (shader model 3 ones pass the translator's check).
    #[test]
    #[ignore]
    fn staged_shaders_parse() {
        let path = std::env::var("TEMPEST_PKG").unwrap();
        let dir = Path::new(&path).parent().unwrap();
        let pkg = tempest_upk::PackageFile::open(&path).and_then(|f| f.load()).unwrap();
        for cache in package_caches(&pkg) {
            let cache = cache.unwrap();
            let st = open_storages(dir, if cache.platform == 0 { "PC-D3D-SM3" } else { "PC-D3D-SM5" });
            let (mut sums, mut staged, mut refused) = (0, 0, std::collections::BTreeMap::<String, usize>::new());
            for s in &cache.shaders {
                let Some(code) = st.iter().find_map(|x| x.code(&s.id).ok().flatten()) else { continue };
                let code = &code[4..];
                if cache.platform != 0 {
                    assert_eq!(dxbc_checksum(code), code[4..20], "{}", s.id);
                    sums += 1;
                }
                if !s.type_name.to_ascii_lowercase().starts_with("tbasepasspixelshader") {
                    continue;
                }
                let out = if cache.platform == 0 { stage_sm3(code, Stage::Tint([1.0, 0.5, 0.25])) } else { stage_sm5(code, Stage::Tint([1.0, 0.5, 0.25])) };
                match out {
                    Ok(out) if cache.platform == 0 => {
                        let before = crate::d3d9::Shader::parse(code).unwrap();
                        let sh = crate::d3d9::Shader::parse(&out).unwrap();
                        sh.check().unwrap();
                        assert_eq!(sh.instruction_count(), before.instruction_count() + 2);
                        staged += 1;
                    }
                    Ok(out) => {
                        let before = crate::dxbc::Shader::parse(code).unwrap();
                        let sh = crate::dxbc::Shader::parse(&out).unwrap();
                        let declared = before.instructions.iter().any(|i| i.opcode == sm5::DCL_TEMPS);
                        assert_eq!(sh.instructions.len(), before.instructions.len() + 2 * before.instructions.iter().filter(|i| i.opcode == sm5::RET).count() + usize::from(!declared));
                        assert_eq!(dxbc_checksum(&out), out[4..20]);
                        staged += 1;
                    }
                    Err(e) => *refused.entry(e).or_default() += 1,
                }
            }
            println!("platform {}: {sums} checksums agree, {staged} base pass pixel shaders staged, refused: {refused:?}", cache.platform);
        }
    }
}
