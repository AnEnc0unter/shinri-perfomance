use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

const BLOCK_SIZE: usize = 4 * 1024 * 1024;

pub struct AsarArchive {
    header: Value,
    data: Vec<u8>,
}

impl AsarArchive {
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| format!("Не удалось прочитать app.asar: {e}"))?;
        if bytes.len() < 16 {
            return Err("Файл app.asar слишком мал или повреждён".to_string());
        }
        let payload_size = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
        let header_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let str_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        if payload_size != 4 || 16 + str_len > bytes.len() || 8 + header_size > bytes.len() {
            return Err("Некорректный заголовок ASAR".to_string());
        }
        let header_json = std::str::from_utf8(&bytes[16..16 + str_len])
            .map_err(|e| format!("Ошибка UTF-8 в заголовке ASAR: {e}"))?;
        let header: Value =
            serde_json::from_str(header_json).map_err(|e| format!("Ошибка JSON ASAR: {e}"))?;
        let data_start = 8 + header_size;
        let data = bytes[data_start..].to_vec();
        Ok(Self { header, data })
    }

    pub fn read_file_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let node = self
            .find_entry(rel_path)
            .ok_or_else(|| format!("Файл не найден в архиве: {rel_path}"))?;
        if node.get("unpacked").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Err(format!("Файл находится в unpacked: {rel_path}"));
        }
        let size = node
            .get("size")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("Нет размера для {rel_path}"))? as usize;
        let offset_str = node
            .get("offset")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Нет смещения для {rel_path}"))?;
        let offset: usize = offset_str
            .parse()
            .map_err(|_| format!("Некорректное смещение для {rel_path}"))?;
        if offset + size > self.data.len() {
            return Err(format!("Выход за пределы архива при чтении {rel_path}"));
        }
        Ok(self.data[offset..offset + size].to_vec())
    }

    pub fn has_file(&self, rel_path: &str) -> bool {
        self.find_entry(rel_path).is_some()
    }

    fn find_entry(&self, rel_path: &str) -> Option<&Value> {
        let mut cur = &self.header;
        for part in rel_path.split('/').filter(|p| !p.is_empty()) {
            cur = cur.get("files")?.get(part)?;
        }
        Some(cur)
    }

    pub fn repack_to_file(
        &self,
        out_path: &Path,
        overrides: &HashMap<String, Vec<u8>>,
        removals: &[&str],
    ) -> Result<(), String> {
        let mut root = self.header.clone();
        for rem in removals {
            remove_entry(&mut root, rem);
        }
        for (path, bytes) in overrides {
            ensure_file_placeholder(&mut root, path, bytes.len());
        }

        let mut new_data = Vec::with_capacity(self.data.len() + 128 * 1024);
        let mut offset: usize = 0;
        rebuild_tree(
            &mut root,
            String::new(),
            &self.data,
            overrides,
            &mut new_data,
            &mut offset,
        )?;

        let json_str =
            serde_json::to_string(&root).map_err(|e| format!("Ошибка сериализации ASAR: {e}"))?;
        let json_bytes = json_str.as_bytes();
        let str_len = json_bytes.len();
        let pad = (4 - (str_len % 4)) % 4;
        let padded_str_len = str_len + pad;
        let string_pickle_size = 4 + padded_str_len;
        let header_pickle_size = 4 + string_pickle_size;

        let mut out = Vec::with_capacity(8 + header_pickle_size + new_data.len());
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&(header_pickle_size as u32).to_le_bytes());
        out.extend_from_slice(&(string_pickle_size as u32).to_le_bytes());
        out.extend_from_slice(&(str_len as u32).to_le_bytes());
        out.extend_from_slice(json_bytes);
        out.resize(out.len() + pad, 0);
        out.extend_from_slice(&new_data);

        let tmp_path = out_path.with_extension("asar.tmp");
        fs::write(&tmp_path, &out).map_err(|e| format!("Ошибка записи временного app.asar: {e}"))?;
        if out_path.exists() {
            fs::remove_file(out_path)
                .map_err(|e| format!("Не удалось заменить app.asar (закройте Shinri Hub): {e}"))?;
        }
        fs::rename(&tmp_path, out_path)
            .map_err(|e| format!("Не удалось переименовать app.asar.tmp: {e}"))?;
        Ok(())
    }
}

fn remove_entry(root: &mut Value, rel_path: &str) {
    let parts: Vec<&str> = rel_path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return;
    }
    let mut cur = root;
    for part in &parts[..parts.len() - 1] {
        let Some(next) = cur.get_mut("files").and_then(|f| f.get_mut(*part)) else {
            return;
        };
        cur = next;
    }
    if let Some(files) = cur.get_mut("files").and_then(|f| f.as_object_mut()) {
        files.remove(parts[parts.len() - 1]);
    }
}

fn ensure_file_placeholder(root: &mut Value, rel_path: &str, size: usize) {
    let parts: Vec<&str> = rel_path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return;
    }
    let mut cur = root;
    for part in &parts[..parts.len() - 1] {
        let files_obj = cur
            .as_object_mut()
            .unwrap()
            .entry("files")
            .or_insert_with(|| Value::Object(Map::new()));
        cur = files_obj
            .as_object_mut()
            .unwrap()
            .entry(*part)
            .or_insert_with(|| {
                let mut m = Map::new();
                m.insert("files".to_string(), Value::Object(Map::new()));
                Value::Object(m)
            });
    }
    let files_obj = cur
        .as_object_mut()
        .unwrap()
        .entry("files")
        .or_insert_with(|| Value::Object(Map::new()));
    let mut entry = Map::new();
    entry.insert("size".to_string(), Value::from(size as u64));
    files_obj
        .as_object_mut()
        .unwrap()
        .insert(parts[parts.len() - 1].to_string(), Value::Object(entry));
}

fn compute_integrity(bytes: &[u8]) -> Value {
    let mut full_hasher = Sha256::new();
    full_hasher.update(bytes);
    let full_hash = hex::encode(full_hasher.finalize());

    let mut blocks = Vec::new();
    if bytes.is_empty() {
        let mut h = Sha256::new();
        h.update([]);
        blocks.push(Value::String(hex::encode(h.finalize())));
    } else {
        for chunk in bytes.chunks(BLOCK_SIZE) {
            let mut h = Sha256::new();
            h.update(chunk);
            blocks.push(Value::String(hex::encode(h.finalize())));
        }
    }

    let mut map = Map::new();
    map.insert("algorithm".to_string(), Value::String("SHA256".to_string()));
    map.insert("hash".to_string(), Value::String(full_hash));
    map.insert("blockSize".to_string(), Value::from(BLOCK_SIZE as u64));
    map.insert("blocks".to_string(), Value::Array(blocks));
    Value::Object(map)
}

fn rebuild_tree(
    node: &mut Value,
    prefix: String,
    old_data: &[u8],
    overrides: &HashMap<String, Vec<u8>>,
    new_data: &mut Vec<u8>,
    offset: &mut usize,
) -> Result<(), String> {
    if let Some(files) = node.get_mut("files").and_then(|v| v.as_object_mut()) {
        for (name, child) in files.iter_mut() {
            let child_path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            rebuild_tree(child, child_path, old_data, overrides, new_data, offset)?;
        }
        return Ok(());
    }

    let obj = node
        .as_object_mut()
        .ok_or_else(|| format!("Некорректный узел ASAR: {prefix}"))?;
    if obj.get("unpacked").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Ok(());
    }
    if obj.get("link").is_some() {
        return Ok(());
    }

    let slice_bytes: Vec<u8>;
    let bytes: &[u8] = if let Some(ov) = overrides.get(&prefix) {
        ov.as_slice()
    } else {
        let size = obj
            .get("size")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("Отсутствует size у {prefix}"))? as usize;
        let old_off: usize = obj
            .get("offset")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Отсутствует offset у {prefix}"))?
            .parse()
            .map_err(|_| format!("Неверный offset у {prefix}"))?;
        if old_off + size > old_data.len() {
            return Err(format!("Повреждены границы данных у {prefix}"));
        }
        slice_bytes = old_data[old_off..old_off + size].to_vec();
        &slice_bytes
    };

    let size = bytes.len();
    obj.insert("size".to_string(), Value::from(size as u64));
    obj.insert("offset".to_string(), Value::String(offset.to_string()));
    obj.insert("integrity".to_string(), compute_integrity(bytes));
    new_data.extend_from_slice(bytes);
    *offset += size;
    Ok(())
}
