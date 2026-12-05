// il2cpp.rs — stock IL2CPP global-metadata reader (v24..v31).
// Header is a sequence of (offset, size) int32 pairs after sanity+version; for v27+
// the second value is a byte size (element count = size / stride). Strides are
// self-calibrated by checking that the name index at each entry head resolves to a
// plausible identifier, so no per-version layout table is needed.

use std::collections::HashMap;

use crate::meta;

pub type Res<T> = Result<T, String>;

// Ordered (offset,size) pair names for v29..v31 (the modern header).
const HDR_V29: &[&str] = &[
    "stringLiteral", "stringLiteralData", "string", "events", "properties", "methods",
    "parameterDefaultValues", "fieldDefaultValues", "fieldAndParameterDefaultValueData",
    "fieldMarshaledSizes", "parameters", "fields", "genericParameters",
    "genericParameterConstraints", "genericContainers", "nestedTypes", "interfaces",
    "vtableMethods", "interfaceOffsets", "typeDefinitions", "images", "assemblies",
    "fieldRefs", "referencedAssemblies", "attributeData", "attributeDataRange",
    "unresolvedIndirectCallParameterTypes", "unresolvedIndirectCallParameterRanges",
    "windowsRuntimeTypeNames", "windowsRuntimeStrings", "exportedTypeDefinitions",
];

pub struct Metadata {
    pub data: Vec<u8>,
    pub version: u32,
    pub pairs: Vec<(String, u32, u32)>,
    pub by_name: HashMap<String, (u32, u32)>,
}

fn le32(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn le16(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

impl Metadata {
    pub fn from_bytes(mut data: Vec<u8>) -> Res<Metadata> {
        let mut magic = le32(&data, 0).unwrap_or(0);
        // Auto-unwrap the Azur container (0x148/0x150 prefix in front of a stock blob).
        if magic == meta::MAGIC_OUTER {
            let enc = le32(&data, 4).unwrap_or(0) as usize;
            if enc == 0 || enc > data.len() {
                return Err("bad container size".into());
            }
            let header = data.len() - enc;
            data.drain(0..header);
            data[0..4].copy_from_slice(&meta::MAGIC_STD.to_le_bytes());
            magic = meta::MAGIC_STD;
        }
        if magic != meta::MAGIC_STD {
            return Err(format!(
                "not stock IL2CPP metadata (magic 0x{magic:08X}); decrypt first"
            ));
        }
        let version = le32(&data, 4).unwrap_or(0);
        let order: &[&str] = HDR_V29; // v29..v31 share this ordering
        let mut pairs = Vec::new();
        let mut by_name = HashMap::new();
        let mut o = 8usize;
        for name in order {
            let off = le32(&data, o).unwrap_or(0);
            let sz = le32(&data, o + 4).unwrap_or(0);
            pairs.push((name.to_string(), off, sz));
            by_name.insert(name.to_string(), (off, sz));
            o += 8;
        }
        Ok(Metadata { data, version, pairs, by_name })
    }

    pub fn table(&self, name: &str) -> Option<(u32, u32)> {
        self.by_name.get(name).copied()
    }

    pub fn table_stride(&self, name: &str, has_ns: bool) -> Option<usize> {
        let (off, sz) = self.table(name)?;
        self.detect_stride(off, sz, has_ns)
    }

    pub fn table_elems(&self, name: &str, stride: usize) -> usize {
        match self.table(name) {
            Some((_, sz)) if stride > 0 => {
                if self.is_size() {
                    sz as usize / stride
                } else {
                    sz as usize
                }
            }
            _ => 0,
        }
    }

    pub fn str_at(&self, idx: u32) -> String {
        let (soff, ssize) = self.by_name.get("string").copied().unwrap_or((0, 0));
        let start = (soff as usize).saturating_add(idx as usize);
        if idx >= ssize || start >= self.data.len() {
            return String::new();
        }
        let end = self.data[start..]
            .iter()
            .position(|&c| c == 0)
            .map(|p| start + p)
            .unwrap_or(self.data.len());
        String::from_utf8_lossy(&self.data[start..end]).to_string()
    }

    /// v27+ headers store byte sizes; element count = size / stride.
    fn is_size(&self) -> bool {
        self.version >= 27
    }

    pub fn header_report(&self) -> String {
        let mut s = format!("stock IL2CPP metadata, version {}\n", self.version);
        for (name, off, sz) in &self.pairs {
            if *off != 0 || *sz != 0 {
                s.push_str(&format!("  {name:<38} off=0x{off:08X} size=0x{sz:08X}\n"));
            }
        }
        s
    }

    fn detect_stride(&self, off: u32, bytes: u32, has_ns: bool) -> Option<usize> {
        if off == 0 || bytes == 0 {
            return None;
        }
        let mut best: Option<(f64, usize)> = None;
        for stride in (4..=0x100).step_by(4) {
            let n = bytes as usize / stride;
            if n == 0 || n > 5_000_000 {
                continue;
            }
            let samples = 48usize.min(n);
            let mut ok = 0usize;
            let mut tot = 0usize;
            for k in 0..samples {
                let i = k * n / samples;
                let e = off as usize + i * stride;
                let Some(ni) = le32(&self.data, e) else { continue };
                let name = self.str_at(ni);
                tot += 1;
                if plausible_name(&name) {
                    if has_ns {
                        let ns = self.str_at(le32(&self.data, e + 4).unwrap_or(u32::MAX));
                        if ns.is_empty() || plausible_name(&ns) {
                            ok += 1;
                        }
                    } else {
                        ok += 1;
                    }
                }
            }
            if tot == 0 {
                continue;
            }
            let score = ok as f64 / tot as f64;
            if best.map(|(b, _)| score > b).unwrap_or(true) {
                best = Some((score, stride));
            }
        }
        match best {
            Some((score, stride)) if score >= 0.6 => Some(stride),
            _ => None,
        }
    }

    fn table_count(&self, stride: usize, bytes: u32) -> usize {
        if self.is_size() && stride > 0 {
            bytes as usize / stride
        } else {
            bytes as usize
        }
    }

    /// Calibrate the images table stride: typeStart@+8 / typeCount@+0xC must tile the
    /// typeDefinitions table exactly (image i+1 starts where image i ends).
    pub fn image_stride(&self) -> Option<usize> {
        let (ioff, isz) = self.table("images")?;
        let tstride = self.table_stride("typeDefinitions", true)?;
        let tn = self.table_elems("typeDefinitions", tstride);
        for st in (8..=0x40).step_by(4) {
            if !(isz as usize).is_multiple_of(st) {
                continue;
            }
            let n = isz as usize / st;
            let mut expect = 0u32;
            let mut ok = true;
            for i in 0..n {
                let e = ioff as usize + i * st;
                let ts = le32(&self.data, e + 8).unwrap_or(u32::MAX);
                let tc = le32(&self.data, e + 0xC).unwrap_or(0);
                if ts != expect {
                    ok = false;
                    break;
                }
                expect += tc;
            }
            if ok && expect as usize == tn {
                return Some(st);
            }
        }
        None
    }

    /// Calibrate the methods table stride by cross-validating against the parameters
    /// table: the sum of every record's parameterCount must equal the parameters
    /// element count and no (paramStart, paramCount) range may overflow it. This is
    /// layout-independent and rejects false strides that only look plausible by name.
    pub fn method_stride(&self) -> Option<usize> {
        let (moff, msz) = self.table("methods")?;
        let (_, psz) = self.table("parameters")?;
        let pn = psz as usize / self.table_stride("parameters", false)?;
        let mut best: Option<(u64, usize)> = None;
        for st in (0x10..=0x40).step_by(4) {
            if !(msz as usize).is_multiple_of(st) || moff as usize + msz as usize > self.data.len() {
                continue;
            }
            let n = msz as usize / st;
            let mut sum = 0u64;
            let mut over = 0usize;
            for i in 0..n {
                let o = moff as usize + i * st;
                let pc = le16(&self.data, o + 0x22).unwrap_or(0) as u64;
                if pc == 0 {
                    continue;
                }
                let ps = le32(&self.data, o + 0x10).unwrap_or(0);
                sum += pc;
                if ps.saturating_add(pc as u32) > pn as u32 {
                    over += 1;
                }
            }
            if over == 0 {
                let err = sum.abs_diff(pn as u64);
                if best.map(|(e, _)| err < e).unwrap_or(true) {
                    best = Some((err, st));
                }
            }
        }
        match best {
            Some((0, st)) => Some(st),
            _ => None,
        }
    }

    pub fn dump_types(&self, out: &mut String) -> Res<()> {
        let (off, sz) = self.table("typeDefinitions").ok_or("no typeDefinitions table")?;
        let stride = self
            .detect_stride(off, sz, true)
            .ok_or("could not calibrate Il2CppTypeDefinition stride")?;
        let n = self.table_count(stride, sz);
        out.push_str(&format!("# types: {n} @0x{off:X}, stride 0x{stride:X}\n"));
        for i in 0..n {
            let e = off as usize + i * stride;
            let Some(ni) = le32(&self.data, e) else { break };
            let nsi = le32(&self.data, e + 4).unwrap_or(0);
            let name = self.str_at(ni);
            let ns = self.str_at(nsi);
            if name.is_empty() {
                continue;
            }
            if ns.is_empty() {
                out.push_str(&format!("{name}\n"));
            } else {
                out.push_str(&format!("{ns}.{name}\n"));
            }
        }
        Ok(())
    }

    /// Full structural dump: type -> fields (name, typeIndex, token) and methods
    /// (name, returnType, paramCount, token). Field *offsets* need the runtime
    /// Il2CppMetadataRegistration in GameAssembly.dll (next stage).
    pub fn dump_full(&self, out: &mut String) -> Res<()> {
        let (toff, tsz) = self.table("typeDefinitions").ok_or("no typeDefinitions")?;
        let tstride = self.detect_stride(toff, tsz, true).ok_or("typedef stride?")?;
        let tn = self.table_count(tstride, tsz);

        let (foff, fsz) = self.table("fields").ok_or("no fields")?;
        let fstride = self
            .detect_stride(foff, fsz, false)
            .ok_or("field stride?")?;
        let (moff, msz) = self.table("methods").ok_or("no methods")?;
        let mstride = self
            .detect_stride(moff, msz, false)
            .ok_or("method stride?")?;

        out.push_str(&format!(
            "// header v{}  types stride 0x{tstride:X} fields stride 0x{fstride:X} methods stride 0x{mstride:X}\n",
            self.version
        ));

        for i in 0..tn {
            let e = toff as usize + i * tstride;
            let (Some(ni), Some(nsi)) = (le32(&self.data, e), le32(&self.data, e + 4)) else {
                break;
            };
            let name = self.str_at(ni);
            let ns = self.str_at(nsi);
            if name.is_empty() {
                continue;
            }
            let full = if ns.is_empty() { name } else { format!("{ns}.{name}") };
            // v29+ Il2CppTypeDefinition: fieldStart@0x20, methodStart@0x24,
            // method_count@0x40, field_count@0x44
            let field_start = le32(&self.data, e + 0x20).unwrap_or(0) as usize;
            let method_start = le32(&self.data, e + 0x24).unwrap_or(0) as usize;
            let method_count = le16(&self.data, e + 0x40).unwrap_or(0) as usize;
            let field_count = le16(&self.data, e + 0x44).unwrap_or(0) as usize;

            out.push_str(&format!("\n// class {full}  fields={field_count} methods={method_count}\n"));
            for k in 0..field_count {
                let fe = foff as usize + (field_start + k) * fstride;
                let Some(fni) = le32(&self.data, fe) else { break };
                let ti = le32(&self.data, fe + 4).unwrap_or(0);
                let tok = le32(&self.data, fe + 8).unwrap_or(0);
                out.push_str(&format!(
                    "  .field  {:<40} typeIndex=0x{ti:X} token=0x{tok:X}\n",
                    self.str_at(fni)
                ));
            }
            for k in 0..method_count {
                let me = moff as usize + (method_start + k) * mstride;
                let Some(mni) = le32(&self.data, me) else { break };
                let ret = le32(&self.data, me + 8).unwrap_or(0);
                let pc = le16(&self.data, me + 0x1E).unwrap_or(0);
                let tok = le32(&self.data, me + 0x14).unwrap_or(0);
                out.push_str(&format!(
                    "  .method {:<40} retType=0x{ret:X} params={pc} token=0x{tok:X}\n",
                    self.str_at(mni)
                ));
            }
        }
        Ok(())
    }

    pub fn search_strings(&self, pat: &str) -> Vec<String> {
        let (soff, ssize) = self.table("string").unwrap_or((0, 0));
        let lo = soff as usize;
        let hi = (soff as usize + ssize as usize).min(self.data.len());
        let mut out = Vec::new();
        for chunk in self.data[lo..hi].split(|&c| c == 0) {
            if !chunk.is_empty() {
                let s = String::from_utf8_lossy(chunk);
                if s.contains(pat) {
                    out.push(s.to_string());
                }
            }
        }
        out
    }
}

fn plausible_name(s: &str) -> bool {
    if s.is_empty() || s.len() > 200 {
        return false;
    }
    s.chars().all(|c| c.is_ascii_alphanumeric() || "_.<>`+-[]/:@".contains(c))
}
