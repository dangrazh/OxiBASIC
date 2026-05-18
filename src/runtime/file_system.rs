use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use crate::runtime::array::{ArrayState, ArrayValue};
use crate::runtime::date::system_time_to_serial;
use crate::runtime::record::RecordRef;
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::{Value, VariantValue};
use crate::vm::{VmError, VmResult};

const VB_ATTR_READ_ONLY: i64 = 0x1;
const VB_ATTR_HIDDEN: i64 = 0x2;
const VB_ATTR_SYSTEM: i64 = 0x4;
const VB_ATTR_DIRECTORY: i64 = 0x10;
const VB_ATTR_ARCHIVE: i64 = 0x20;

#[derive(Debug, Default)]
pub struct FileSystemState {
    handles: BTreeMap<i32, OpenFile>,
}

#[derive(Debug)]
struct OpenFile {
    path: PathBuf,
    mode: FileMode,
    content: Vec<u8>,
    position: usize,
    record_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileMode {
    Input,
    Output,
    Append,
    Binary,
    Random,
}

impl FileSystemState {
    pub fn free_file(&self) -> i32 {
        let mut candidate = 1;
        while self.handles.contains_key(&candidate) {
            candidate += 1;
        }
        candidate
    }

    pub fn open(
        &mut self,
        path: impl Into<PathBuf>,
        mode: &str,
        number: i32,
        record_len: Option<usize>,
    ) -> VmResult<()> {
        if number <= 0 {
            return Err(VmError::runtime("file number must be positive"));
        }
        if self.handles.contains_key(&number) {
            return Err(VmError::runtime(format!("file #{number} is already open")));
        }

        let path = path.into();
        let mode = FileMode::parse(mode)?;
        let content = match mode {
            FileMode::Input => fs::read(&path).map_err(|error| {
                VmError::runtime(format!("failed to open `{}`: {error}", path.display()))
            })?,
            FileMode::Output => Vec::new(),
            FileMode::Append | FileMode::Binary | FileMode::Random => {
                if path.exists() {
                    fs::read(&path).map_err(|error| {
                        VmError::runtime(format!("failed to open `{}`: {error}", path.display()))
                    })?
                } else {
                    Vec::new()
                }
            }
        };
        let record_len = match mode {
            FileMode::Random => record_len.unwrap_or(128),
            _ => 0,
        };
        if mode == FileMode::Random && record_len == 0 {
            return Err(VmError::runtime("random-access files require Len > 0"));
        }
        let position = match mode {
            FileMode::Append => content.len(),
            _ => 0,
        };

        self.handles.insert(
            number,
            OpenFile {
                path,
                mode,
                content,
                position,
                record_len,
            },
        );
        Ok(())
    }

    pub fn close(&mut self, number: Option<i32>) -> VmResult<()> {
        match number {
            Some(number) => self.close_one(number),
            None => {
                let open_numbers = self.handles.keys().copied().collect::<Vec<_>>();
                for number in open_numbers {
                    self.close_one(number)?;
                }
                Ok(())
            }
        }
    }

    pub fn reset(&mut self) -> VmResult<()> {
        self.close(None)
    }

    pub fn print(&mut self, number: i32, line: &str) -> VmResult<()> {
        let file = self.handle_mut(number)?;
        file.ensure_text_writable()?;
        file.write_bytes(line.as_bytes());
        file.write_bytes(b"\r\n");
        Ok(())
    }

    pub fn write(&mut self, number: i32, record: &str) -> VmResult<()> {
        self.print(number, record)
    }

    pub fn input(&mut self, number: i32, count: usize) -> VmResult<String> {
        let file = self.handle_mut(number)?;
        file.ensure_text_readable()?;
        file.read_chars(count)
    }

    pub fn input_bytes(&mut self, number: i32, count: usize) -> VmResult<String> {
        let file = self.handle_mut(number)?;
        file.ensure_binary_readable()?;
        file.read_bytes(count)
    }

    pub fn line_input(&mut self, number: i32) -> VmResult<String> {
        let file = self.handle_mut(number)?;
        file.ensure_text_readable()?;
        file.read_line()
    }

    pub fn eof(&self, number: i32) -> VmResult<bool> {
        Ok(self.handle(number)?.position >= self.handle(number)?.content.len())
    }

    pub fn lof(&self, number: i32) -> VmResult<i64> {
        Ok(self.handle(number)?.content.len() as i64)
    }

    pub fn loc(&self, number: i32) -> VmResult<i64> {
        Ok(self.handle(number)?.loc())
    }

    pub fn seek(&mut self, number: i32, position: Option<i64>) -> VmResult<i64> {
        let file = self.handle_mut(number)?;
        if let Some(position) = position {
            file.set_seek_position(position)?;
        }
        Ok(file.seek_position())
    }

    pub fn file_len(&self, path: &str) -> VmResult<i64> {
        let metadata = fs::metadata(path)
            .map_err(|error| VmError::runtime(format!("failed to stat `{path}`: {error}")))?;
        Ok(metadata.len() as i64)
    }

    pub fn file_attr(&self, number: i32, return_type: i32) -> VmResult<i64> {
        let file = self.handle(number)?;
        match return_type {
            1 => Ok(file.mode.file_attr_code()),
            2 => Ok(file.mode.access_attr_code()),
            other => Err(VmError::runtime(format!(
                "FileAttr only supports return types 1 and 2, got {other}"
            ))),
        }
    }

    pub fn file_date_time(&self, path: &str) -> VmResult<f64> {
        let metadata = fs::metadata(path)
            .map_err(|error| VmError::runtime(format!("failed to stat `{path}`: {error}")))?;
        let modified = metadata.modified().map_err(|error| {
            VmError::runtime(format!("failed to read `{path}` timestamp: {error}"))
        })?;
        system_time_to_serial(modified)
    }

    pub fn get_attr(&self, path: &str) -> VmResult<i64> {
        let metadata = fs::metadata(path)
            .map_err(|error| VmError::runtime(format!("failed to stat `{path}`: {error}")))?;
        Ok(metadata_to_vb_attrs(&metadata))
    }

    pub fn set_attr(&self, path: &str, attrs: i64) -> VmResult<()> {
        if attrs & (VB_ATTR_HIDDEN | VB_ATTR_SYSTEM | VB_ATTR_ARCHIVE) != 0 {
            return Err(VmError::runtime(
                "SetAttr currently supports only vbNormal and vbReadOnly changes",
            ));
        }
        let metadata = fs::metadata(path)
            .map_err(|error| VmError::runtime(format!("failed to stat `{path}`: {error}")))?;
        let mut permissions = metadata.permissions();
        permissions.set_readonly(attrs & VB_ATTR_READ_ONLY != 0);
        fs::set_permissions(path, permissions).map_err(|error| {
            VmError::runtime(format!("failed to update `{path}` attributes: {error}"))
        })
    }

    pub fn put(
        &mut self,
        number: i32,
        position: Option<i64>,
        cell: &ReferenceCell,
    ) -> VmResult<()> {
        let file = self.handle_mut(number)?;
        file.ensure_random_access_writable()?;
        if let Some(position) = position {
            file.set_seek_position(position)?;
        }
        let mut bytes = Vec::new();
        serialize_cell(cell, &mut bytes)?;
        if file.mode == FileMode::Random {
            if bytes.len() > file.record_len {
                return Err(VmError::runtime(format!(
                    "Put payload ({}) exceeds random record length {}",
                    bytes.len(),
                    file.record_len
                )));
            }
            bytes.resize(file.record_len, 0);
        }
        file.write_bytes(&bytes);
        Ok(())
    }

    pub fn get(
        &mut self,
        number: i32,
        position: Option<i64>,
        cell: &ReferenceCell,
    ) -> VmResult<()> {
        let file = self.handle_mut(number)?;
        file.ensure_random_access_readable()?;
        if let Some(position) = position {
            file.set_seek_position(position)?;
        }

        if file.mode == FileMode::Random {
            let start = file.position;
            let end = start.saturating_add(file.record_len);
            let mut buffer = vec![0; file.record_len];
            if start < file.content.len() {
                let available_end = end.min(file.content.len());
                buffer[..available_end - start]
                    .copy_from_slice(&file.content[start..available_end]);
            }
            let mut cursor = 0usize;
            deserialize_into_cell(cell, &buffer, &mut cursor)?;
            file.position = end;
            return Ok(());
        }

        let mut cursor = file.position;
        deserialize_into_cell(cell, &file.content, &mut cursor)?;
        file.position = cursor;
        Ok(())
    }

    fn handle(&self, number: i32) -> VmResult<&OpenFile> {
        self.handles
            .get(&number)
            .ok_or_else(|| VmError::runtime(format!("file #{number} is not open")))
    }

    fn handle_mut(&mut self, number: i32) -> VmResult<&mut OpenFile> {
        self.handles
            .get_mut(&number)
            .ok_or_else(|| VmError::runtime(format!("file #{number} is not open")))
    }

    fn close_one(&mut self, number: i32) -> VmResult<()> {
        let Some(file) = self.handles.remove(&number) else {
            return Err(VmError::runtime(format!("file #{number} is not open")));
        };
        file.flush()
    }
}

impl OpenFile {
    fn ensure_text_readable(&self) -> VmResult<()> {
        match self.mode {
            FileMode::Input => Ok(()),
            FileMode::Binary | FileMode::Random => Err(VmError::runtime(format!(
                "file `{}` is not open for text input",
                self.path.display()
            ))),
            FileMode::Output | FileMode::Append => Err(VmError::runtime(format!(
                "file `{}` is not open for input",
                self.path.display()
            ))),
        }
    }

    fn ensure_binary_readable(&self) -> VmResult<()> {
        match self.mode {
            FileMode::Input | FileMode::Binary => Ok(()),
            FileMode::Random => Err(VmError::runtime(format!(
                "file `{}` uses Get for random access reads",
                self.path.display()
            ))),
            FileMode::Output | FileMode::Append => Err(VmError::runtime(format!(
                "file `{}` is not open for input",
                self.path.display()
            ))),
        }
    }

    fn ensure_text_writable(&self) -> VmResult<()> {
        match self.mode {
            FileMode::Output | FileMode::Append => Ok(()),
            FileMode::Input | FileMode::Binary | FileMode::Random => Err(VmError::runtime(
                format!("file `{}` is not open for text output", self.path.display()),
            )),
        }
    }

    fn ensure_random_access_readable(&self) -> VmResult<()> {
        match self.mode {
            FileMode::Binary | FileMode::Random => Ok(()),
            _ => Err(VmError::runtime(format!(
                "file `{}` is not open for Get",
                self.path.display()
            ))),
        }
    }

    fn ensure_random_access_writable(&self) -> VmResult<()> {
        match self.mode {
            FileMode::Binary | FileMode::Random => Ok(()),
            _ => Err(VmError::runtime(format!(
                "file `{}` is not open for Put",
                self.path.display()
            ))),
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        if self.position > self.content.len() {
            self.content.resize(self.position, 0);
        }

        let end = self.position + bytes.len();
        if end > self.content.len() {
            self.content.resize(end, 0);
        }

        self.content[self.position..end].copy_from_slice(bytes);
        self.position = end;
    }

    fn read_chars(&mut self, count: usize) -> VmResult<String> {
        let remaining = &self.content[self.position..];
        if remaining.is_empty() {
            return Ok(String::new());
        }
        let text = String::from_utf8_lossy(remaining);
        if count >= text.len() {
            self.position = self.content.len();
            return Ok(text.into_owned());
        }
        let mut consumed_bytes = 0usize;
        for ch in text.chars().take(count) {
            consumed_bytes += ch.len_utf8();
        }
        let result = text[..consumed_bytes].to_string();
        self.position += consumed_bytes;
        Ok(result)
    }

    fn read_bytes(&mut self, count: usize) -> VmResult<String> {
        let end = self.position.saturating_add(count).min(self.content.len());
        let result = String::from_utf8_lossy(&self.content[self.position..end]).into_owned();
        self.position = end;
        Ok(result)
    }

    fn read_line(&mut self) -> VmResult<String> {
        let remaining = &self.content[self.position..];
        if remaining.is_empty() {
            return Ok(String::new());
        }

        let newline = remaining.iter().position(|byte| *byte == b'\n');
        let (line_end, skip) = match newline {
            Some(index) if index > 0 && remaining[index - 1] == b'\r' => (index - 1, index + 1),
            Some(index) => (index, index + 1),
            None => (remaining.len(), remaining.len()),
        };
        let line = String::from_utf8_lossy(&remaining[..line_end]).into_owned();
        self.position += skip;
        Ok(line)
    }

    fn seek_position(&self) -> i64 {
        match self.mode {
            FileMode::Random => (self.position / self.record_len.max(1) + 1) as i64,
            _ => self.position as i64 + 1,
        }
    }

    fn set_seek_position(&mut self, position: i64) -> VmResult<()> {
        let offset = position.saturating_sub(1).max(0) as usize;
        self.position = match self.mode {
            FileMode::Random => offset
                .checked_mul(self.record_len.max(1))
                .ok_or_else(|| VmError::runtime("seek position overflow"))?,
            FileMode::Input | FileMode::Output | FileMode::Append => offset.min(self.content.len()),
            FileMode::Binary => offset,
        };
        Ok(())
    }

    fn loc(&self) -> i64 {
        self.seek_position()
    }

    fn flush(self) -> VmResult<()> {
        match self.mode {
            FileMode::Input => Ok(()),
            FileMode::Output | FileMode::Append | FileMode::Binary | FileMode::Random => {
                fs::write(&self.path, self.content).map_err(|error| {
                    VmError::runtime(format!(
                        "failed to write `{}`: {error}",
                        self.path.display()
                    ))
                })
            }
        }
    }
}

impl FileMode {
    fn parse(text: &str) -> VmResult<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "input" => Ok(Self::Input),
            "output" => Ok(Self::Output),
            "append" => Ok(Self::Append),
            "binary" => Ok(Self::Binary),
            "random" => Ok(Self::Random),
            other => Err(VmError::runtime(format!("unsupported file mode `{other}`"))),
        }
    }

    fn file_attr_code(self) -> i64 {
        match self {
            FileMode::Input => 1,
            FileMode::Output => 2,
            FileMode::Random => 4,
            FileMode::Append => 8,
            FileMode::Binary => 32,
        }
    }

    fn access_attr_code(self) -> i64 {
        match self {
            FileMode::Input => 1,
            FileMode::Output | FileMode::Append => 2,
            FileMode::Binary | FileMode::Random => 3,
        }
    }
}

fn serialize_cell(cell: &ReferenceCell, output: &mut Vec<u8>) -> VmResult<()> {
    if let Some(len) = cell.fixed_string_len() {
        let text = match cell.get() {
            Value::String(text) => text,
            Value::Variant(VariantValue::String(text)) => text,
            other => {
                return Err(VmError::runtime(format!(
                    "cannot Put {:?} as fixed string",
                    other.ty()
                )));
            }
        };
        let bytes = text.as_bytes();
        let end = bytes.len().min(len);
        output.extend_from_slice(&bytes[..end]);
        if end < len {
            output.resize(output.len() + (len - end), b' ');
        }
        return Ok(());
    }

    serialize_value(&cell.get(), output)
}

fn serialize_value(value: &Value, output: &mut Vec<u8>) -> VmResult<()> {
    match value {
        Value::Integer(value) => {
            output.extend_from_slice(&(*value as i16).to_le_bytes());
            Ok(())
        }
        Value::Long(value) => {
            output.extend_from_slice(&(*value as i32).to_le_bytes());
            Ok(())
        }
        Value::Single(value) => {
            output.extend_from_slice(&value.to_le_bytes());
            Ok(())
        }
        Value::Double(value) | Value::Date(value) | Value::Decimal(value) => {
            output.extend_from_slice(&value.to_le_bytes());
            Ok(())
        }
        Value::Currency(value) => {
            output.extend_from_slice(&value.to_le_bytes());
            Ok(())
        }
        Value::Boolean(value) => {
            let encoded: i16 = if *value { -1 } else { 0 };
            output.extend_from_slice(&encoded.to_le_bytes());
            Ok(())
        }
        Value::String(text) => {
            let bytes = text.as_bytes();
            let len = i32::try_from(bytes.len())
                .map_err(|_| VmError::runtime("string is too large for Put"))?;
            output.extend_from_slice(&len.to_le_bytes());
            output.extend_from_slice(bytes);
            Ok(())
        }
        Value::Array(array) => serialize_array(&array.borrow(), output),
        Value::Record(record) => serialize_record(record, output),
        Value::Variant(variant) => serialize_variant(variant, output),
        Value::Object(_) | Value::Void => Err(VmError::runtime(
            "Put does not support object or empty values in the current runtime",
        )),
    }
}

fn serialize_variant(value: &VariantValue, output: &mut Vec<u8>) -> VmResult<()> {
    match value {
        VariantValue::Empty | VariantValue::Null | VariantValue::Error(_) => Err(VmError::runtime(
            "Put does not support Empty, Null, or CVErr variants in the current runtime",
        )),
        VariantValue::Integer(value) => serialize_value(&Value::Integer(*value), output),
        VariantValue::Long(value) => serialize_value(&Value::Long(*value), output),
        VariantValue::Single(value) => serialize_value(&Value::Single(*value), output),
        VariantValue::Double(value) => serialize_value(&Value::Double(*value), output),
        VariantValue::Date(value) => serialize_value(&Value::Date(*value), output),
        VariantValue::Currency(value) => serialize_value(&Value::Currency(*value), output),
        VariantValue::Decimal(value) => serialize_value(&Value::Decimal(*value), output),
        VariantValue::Boolean(value) => serialize_value(&Value::Boolean(*value), output),
        VariantValue::String(text) => serialize_value(&Value::String(text.clone()), output),
        VariantValue::Array(array) => serialize_array(&array.borrow(), output),
        VariantValue::Object(_) => Err(VmError::runtime(
            "Put does not support object variants in the current runtime",
        )),
        VariantValue::Record(record) => serialize_record(record, output),
    }
}

fn serialize_array(array: &ArrayValue, output: &mut Vec<u8>) -> VmResult<()> {
    if array.state != ArrayState::Allocated {
        return Err(VmError::runtime(
            "Put requires arrays to be allocated before serialization",
        ));
    }
    for cell in &array.elements {
        serialize_cell(cell, output)?;
    }
    Ok(())
}

fn serialize_record(record: &RecordRef, output: &mut Vec<u8>) -> VmResult<()> {
    let record = record.borrow();
    for field in &record.fields {
        serialize_cell(field, output)?;
    }
    Ok(())
}

fn deserialize_into_cell(cell: &ReferenceCell, source: &[u8], cursor: &mut usize) -> VmResult<()> {
    if let Some(len) = cell.fixed_string_len() {
        let bytes = read_bytes_padded(source, cursor, len);
        cell.set(Value::String(Rc::from(&*String::from_utf8_lossy(&bytes))));
        return Ok(());
    }

    match cell.get() {
        Value::Integer(_) => {
            cell.set(Value::Integer(i32::from(read_i16(source, cursor))));
            Ok(())
        }
        Value::Long(_) => {
            cell.set(Value::Long(i64::from(read_i32(source, cursor))));
            Ok(())
        }
        Value::Single(_) => {
            cell.set(Value::Single(read_f32(source, cursor)));
            Ok(())
        }
        Value::Double(_) => {
            cell.set(Value::Double(read_f64(source, cursor)));
            Ok(())
        }
        Value::Date(_) => {
            cell.set(Value::Date(read_f64(source, cursor)));
            Ok(())
        }
        Value::Currency(_) => {
            cell.set(Value::Currency(read_i64(source, cursor)));
            Ok(())
        }
        Value::Decimal(_) => {
            cell.set(Value::Decimal(read_f64(source, cursor)));
            Ok(())
        }
        Value::Boolean(_) => {
            cell.set(Value::Boolean(read_i16(source, cursor) != 0));
            Ok(())
        }
        Value::String(_) => {
            let len = usize::try_from(read_i32(source, cursor).max(0)).unwrap_or(0);
            let bytes = read_bytes_padded(source, cursor, len);
            cell.set(Value::String(Rc::from(&*String::from_utf8_lossy(&bytes))));
            Ok(())
        }
        Value::Array(array) => deserialize_array(array, source, cursor),
        Value::Record(record) => deserialize_record(record, source, cursor),
        Value::Variant(_) | Value::Object(_) | Value::Void => Err(VmError::runtime(
            "Get does not support this target type in the current runtime",
        )),
    }
}

fn deserialize_array(
    array: std::rc::Rc<std::cell::RefCell<ArrayValue>>,
    source: &[u8],
    cursor: &mut usize,
) -> VmResult<()> {
    let elements = {
        let array = array.borrow();
        if array.state != ArrayState::Allocated {
            return Err(VmError::runtime(
                "Get requires arrays to be allocated before deserialization",
            ));
        }
        array.elements.clone()
    };
    for cell in elements {
        deserialize_into_cell(&cell, source, cursor)?;
    }
    Ok(())
}

fn deserialize_record(record: RecordRef, source: &[u8], cursor: &mut usize) -> VmResult<()> {
    let fields = record.borrow().fields.clone();
    for field in fields {
        deserialize_into_cell(&field, source, cursor)?;
    }
    Ok(())
}

fn read_bytes_padded(source: &[u8], cursor: &mut usize, len: usize) -> Vec<u8> {
    let start = *cursor;
    let end = start.saturating_add(len);
    *cursor = end;
    let available_end = end.min(source.len());
    let mut bytes = vec![0; len];
    if start < available_end {
        bytes[..available_end - start].copy_from_slice(&source[start..available_end]);
    }
    bytes
}

fn read_i16(source: &[u8], cursor: &mut usize) -> i16 {
    i16::from_le_bytes(
        read_bytes_padded(source, cursor, 2)
            .try_into()
            .expect("fixed width"),
    )
}

fn read_i32(source: &[u8], cursor: &mut usize) -> i32 {
    i32::from_le_bytes(
        read_bytes_padded(source, cursor, 4)
            .try_into()
            .expect("fixed width"),
    )
}

fn read_i64(source: &[u8], cursor: &mut usize) -> i64 {
    i64::from_le_bytes(
        read_bytes_padded(source, cursor, 8)
            .try_into()
            .expect("fixed width"),
    )
}

fn read_f32(source: &[u8], cursor: &mut usize) -> f32 {
    f32::from_le_bytes(
        read_bytes_padded(source, cursor, 4)
            .try_into()
            .expect("fixed width"),
    )
}

fn read_f64(source: &[u8], cursor: &mut usize) -> f64 {
    f64::from_le_bytes(
        read_bytes_padded(source, cursor, 8)
            .try_into()
            .expect("fixed width"),
    )
}

fn metadata_to_vb_attrs(metadata: &fs::Metadata) -> i64 {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        let attrs = metadata.file_attributes();
        let mut result = 0i64;
        if attrs & 0x1 != 0 {
            result |= VB_ATTR_READ_ONLY;
        }
        if attrs & 0x2 != 0 {
            result |= VB_ATTR_HIDDEN;
        }
        if attrs & 0x4 != 0 {
            result |= VB_ATTR_SYSTEM;
        }
        if attrs & 0x10 != 0 {
            result |= VB_ATTR_DIRECTORY;
        }
        if attrs & 0x20 != 0 {
            result |= VB_ATTR_ARCHIVE;
        }
        result
    }

    #[cfg(not(windows))]
    {
        let mut result = 0i64;
        if metadata.permissions().readonly() {
            result |= VB_ATTR_READ_ONLY;
        }
        if metadata.is_dir() {
            result |= VB_ATTR_DIRECTORY;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::{FileSystemState, VB_ATTR_READ_ONLY};
    use crate::runtime::reference_cell::ReferenceCell;
    use crate::runtime::value::Value;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn binary_roundtrip_preserves_long_and_fixed_string() {
        let path = temp_file_path("binary_roundtrip.dat");
        let mut files = FileSystemState::default();
        let long_value = ReferenceCell::new(Value::Long(42));
        let fixed = ReferenceCell::new_fixed_string(4);
        fixed.set(Value::String("AB".to_string().into()));

        files.open(&path, "Binary", 1, None).unwrap();
        files.put(1, None, &long_value).unwrap();
        files.put(1, None, &fixed).unwrap();
        files.close(Some(1)).unwrap();

        let read_long = ReferenceCell::new(Value::Long(0));
        let read_fixed = ReferenceCell::new_fixed_string(4);
        files.open(&path, "Binary", 1, None).unwrap();
        files.get(1, None, &read_long).unwrap();
        files.get(1, None, &read_fixed).unwrap();
        assert_eq!(files.loc(1).unwrap(), 9);
        files.close(Some(1)).unwrap();

        assert_eq!(read_long.get(), Value::Long(42));
        assert_eq!(read_fixed.get(), Value::String("AB  ".to_string().into()));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn random_roundtrip_uses_record_length() {
        let path = temp_file_path("random_roundtrip.dat");
        let mut files = FileSystemState::default();
        let record = ReferenceCell::new_fixed_string(4);
        record.set(Value::String("AB".to_string().into()));

        files.open(&path, "Random", 1, Some(4)).unwrap();
        files.put(1, Some(2), &record).unwrap();
        assert_eq!(files.loc(1).unwrap(), 3);
        let read_record = ReferenceCell::new_fixed_string(4);
        files.get(1, Some(2), &read_record).unwrap();
        assert_eq!(read_record.get(), Value::String("AB  ".to_string().into()));
        files.close(Some(1)).unwrap();
        let _ = fs::remove_file(path);
    }

    #[test]
    fn metadata_helpers_roundtrip_read_only() {
        let path = temp_file_path("attrs.txt");
        fs::write(&path, "content").unwrap();
        let files = FileSystemState::default();

        files
            .set_attr(path.to_str().unwrap(), VB_ATTR_READ_ONLY)
            .unwrap();
        let attrs = files.get_attr(path.to_str().unwrap()).unwrap();
        assert_ne!(attrs & VB_ATTR_READ_ONLY, 0);

        files.set_attr(path.to_str().unwrap(), 0).unwrap();
        let attrs = files.get_attr(path.to_str().unwrap()).unwrap();
        assert_eq!(attrs & VB_ATTR_READ_ONLY, 0);

        let _ = fs::remove_file(path);
    }

    fn temp_file_path(name: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("vba_runtime_{}_{}", std::process::id(), name));
        path
    }
}
