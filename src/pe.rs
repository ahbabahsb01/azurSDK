// pe.rs — minimal PE32/PE32+ reader: sections, image base, export table.
// Zero external deps. Enough to map RVA<->file offset and resolve il2cpp_* exports.

use std::collections::BTreeMap;

pub type Res<T> = Result<T, String>;

#[derive(Clone, Debug)]
pub struct Section {
    pub name: String,
    pub va: u32,
    pub vsize: u32,
    pub raw: u32,
    pub rsize: u32,
}

#[derive(Debug)]
pub struct Pe {
    pub data: Vec<u8>,
    pub image_base: u64,
    pub machine: u16,
    pub subsystem: u16,
    pub entry_rva: u32,
    pub sections: Vec<Section>,
    pub exports: BTreeMap<String, u32>,
}

fn ru16(d: &[u8], o: usize) -> Res<u16> {
    d.get(o..o + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| format!("oob u16 @0x{o:x}"))
}
fn ru32(d: &[u8], o: usize) -> Res<u32> {
    d.get(o..o + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| format!("oob u32 @0x{o:x}"))
}
fn ru64(d: &[u8], o: usize) -> Res<u64> {
    d.get(o..o + 8)
        .map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
        .ok_or_else(|| format!("oob u64 @0x{o:x}"))
}

fn cstr(d: &[u8], o: usize, max: usize) -> String {
    if o >= d.len() {
        return String::new();
    }
    let limit = (o + max).min(d.len());
    let seg = &d[o..limit];
    let end = seg
        .iter()
        .position(|&c| c == 0)
        .map(|p| o + p)
        .unwrap_or(limit);
    String::from_utf8_lossy(&d[o..end]).to_string()
}

impl Pe {
    pub fn open(path: &str) -> Res<Pe> {
        let data = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
        Pe::from_bytes(data)
    }

    pub fn from_bytes(data: Vec<u8>) -> Res<Pe> {
        if data.len() < 0x40 || &data[0..2] != b"MZ" {
            return Err("not a PE: missing MZ".into());
        }
        let e_lfanew = ru32(&data, 0x3C)? as usize;
        if data.get(e_lfanew..e_lfanew + 4) != Some(b"PE\0\0") {
            return Err("not a PE: missing PE signature".into());
        }
        let coff = e_lfanew + 4;
        let machine = ru16(&data, coff)?;
        let nsec = ru16(&data, coff + 2)? as usize;
        let optsz = ru16(&data, coff + 16)? as usize;
        let opt = coff + 20;
        let magic = ru16(&data, opt)?;
        let (image_base, ddoff, entry_rva, subsystem) = if magic == 0x20B {
            (ru64(&data, opt + 24)?, opt + 112, ru32(&data, opt + 16)?, ru16(&data, opt + 68)?)
        } else {
            (ru32(&data, opt + 28)? as u64, opt + 96, ru32(&data, opt + 16)?, ru16(&data, opt + 68)?)
        };

        let mut sections = Vec::with_capacity(nsec);
        let so = opt + optsz;
        for i in 0..nsec {
            let o = so + i * 40;
            sections.push(Section {
                name: cstr(&data, o, 8),
                vsize: ru32(&data, o + 8)?,
                va: ru32(&data, o + 12)?,
                rsize: ru32(&data, o + 16)?,
                raw: ru32(&data, o + 20)?,
            });
        }

        let mut pe = Pe {
            data,
            image_base,
            machine,
            subsystem,
            entry_rva,
            sections,
            exports: BTreeMap::new(),
        };
        pe.parse_exports(ddoff)?;
        Ok(pe)
    }

    pub fn is_64(&self) -> bool {
        self.machine == 0x8664
    }

    pub fn section_for(&self, rva: u32) -> Option<&Section> {
        self.sections.iter().find(|s| rva >= s.va && rva < s.va + s.vsize.max(s.rsize))
    }

    pub fn rva_to_off(&self, rva: u32) -> Option<usize> {
        let s = self.section_for(rva)?;
        let off = s.raw as usize + (rva - s.va) as usize;
        // guard: must fall inside the raw data of this section
        if (rva - s.va) < s.rsize {
            Some(off)
        } else {
            None
        }
    }

    pub fn off_to_rva(&self, off: usize) -> Option<u32> {
        self.sections
            .iter()
            .find(|s| off >= s.raw as usize && off < (s.raw + s.rsize) as usize)
            .map(|s| s.va + (off as u32 - s.raw))
    }

    pub fn u32_at_rva(&self, rva: u32) -> Res<u32> {
        let off = self.rva_to_off(rva).ok_or_else(|| format!("unmapped rva 0x{rva:x}"))?;
        ru32(&self.data, off)
    }

    pub fn u64_at_rva(&self, rva: u32) -> Res<u64> {
        let off = self.rva_to_off(rva).ok_or_else(|| format!("unmapped rva 0x{rva:x}"))?;
        ru64(&self.data, off)
    }

    pub fn va(&self, rva: u32) -> u64 {
        self.image_base + rva as u64
    }

    fn parse_exports(&mut self, ddoff: usize) -> Res<()> {
        let exp_rva = ru32(&self.data, ddoff)?;
        let exp_size = ru32(&self.data, ddoff + 4)?;
        if exp_rva == 0 || exp_size == 0 {
            return Ok(());
        }
        let eo = self.rva_to_off(exp_rva).ok_or("export dir unmapped")?;
        let nfun = ru32(&self.data, eo + 20)? as usize;
        let nnam = ru32(&self.data, eo + 24)? as usize;
        let afun = ru32(&self.data, eo + 28)?;
        let anames = ru32(&self.data, eo + 32)?;
        let aords = ru32(&self.data, eo + 36)?;

        let names_off = self.rva_to_off(anames).ok_or("export names unmapped")?;
        let fun_off = self.rva_to_off(afun).ok_or("export funcs unmapped")?;
        let ords_off = self.rva_to_off(aords).ok_or("export ords unmapped")?;

        for i in 0..nnam.min(nfun) {
            let name_rva = ru32(&self.data, names_off + i * 4)?;
            let Some(no) = self.rva_to_off(name_rva) else { continue };
            let name = cstr(&self.data, no, 256);
            let ord = ru16(&self.data, ords_off + i * 2)? as usize;
            let fun_rva = ru32(&self.data, fun_off + ord * 4)?;
            self.exports.insert(name, fun_rva);
        }
        Ok(())
    }

    pub fn export(&self, name: &str) -> Option<u32> {
        self.exports.get(name).copied()
    }

    pub fn il2cpp_exports(&self) -> Vec<(String, u32)> {
        self.exports
            .iter()
            .filter(|(k, _)| k.starts_with("il2cpp_"))
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    }
}
