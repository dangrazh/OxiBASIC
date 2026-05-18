use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellAddress {
    pub row: i64,
    pub column: i64,
}

impl CellAddress {
    pub fn new(row: i64, column: i64) -> Result<Self, AddressParseError> {
        if row < 1 {
            return Err(AddressParseError::new(format!(
                "row index must be 1-based, got {row}"
            )));
        }
        if column < 1 {
            return Err(AddressParseError::new(format!(
                "column index must be 1-based, got {column}"
            )));
        }
        Ok(Self { row, column })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeAddress {
    pub start: CellAddress,
    pub end: CellAddress,
}

impl RangeAddress {
    pub fn single_cell(row: i64, column: i64) -> Result<Self, AddressParseError> {
        let cell = CellAddress::new(row, column)?;
        Ok(Self {
            start: cell,
            end: cell,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressParseError {
    message: String,
}

impl AddressParseError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for AddressParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AddressParseError {}

pub fn column_label_to_index(label: &str) -> Result<i64, AddressParseError> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(AddressParseError::new("column label cannot be empty"));
    }
    let mut value = 0i64;
    for ch in trimmed.chars() {
        if !ch.is_ascii_alphabetic() {
            return Err(AddressParseError::new(format!(
                "invalid column label `{label}`"
            )));
        }
        value = value
            .checked_mul(26)
            .and_then(|n| Some(n + i64::from(ch.to_ascii_uppercase() as u8 - b'A') + 1))
            .ok_or_else(|| AddressParseError::new("column label overflowed"))?;
    }
    Ok(value)
}

pub fn index_to_column_label(index: i64) -> Result<String, AddressParseError> {
    if index < 1 {
        return Err(AddressParseError::new(format!(
            "column index must be 1-based, got {index}"
        )));
    }
    let mut value = index;
    let mut chars = Vec::new();
    while value > 0 {
        value -= 1;
        let digit = (value % 26) as u8;
        chars.push((b'A' + digit) as char);
        value /= 26;
    }
    chars.reverse();
    Ok(chars.into_iter().collect())
}

pub fn parse_cell_address(input: &str) -> Result<CellAddress, AddressParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AddressParseError::new("cell address cannot be empty"));
    }

    let mut split_at = None;
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() {
            split_at = Some(idx);
            break;
        }
        if !ch.is_ascii_alphabetic() {
            return Err(AddressParseError::new(format!(
                "invalid cell address `{input}`"
            )));
        }
    }

    let Some(split_at) = split_at else {
        return Err(AddressParseError::new(format!(
            "cell address `{input}` must include a row number"
        )));
    };
    let (column_label, row_text) = trimmed.split_at(split_at);
    if row_text.is_empty() || !row_text.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(AddressParseError::new(format!(
            "invalid row component in cell address `{input}`"
        )));
    }

    let column = column_label_to_index(column_label)?;
    let row = row_text.parse::<i64>().map_err(|_| {
        AddressParseError::new(format!("invalid row component in cell address `{input}`"))
    })?;
    CellAddress::new(row, column)
}

pub fn parse_range_address(input: &str) -> Result<RangeAddress, AddressParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AddressParseError::new("range address cannot be empty"));
    }

    if let Some((left, right)) = trimmed.split_once(':') {
        if right.contains(':') {
            return Err(AddressParseError::new(format!(
                "range address `{input}` contains too many separators"
            )));
        }
        let start = parse_cell_address(left)?;
        let end = parse_cell_address(right)?;
        Ok(RangeAddress { start, end })
    } else {
        RangeAddress::single_cell_from_cell(parse_cell_address(trimmed)?)
    }
}

pub fn cells_address(row: i64, column: i64) -> Result<CellAddress, AddressParseError> {
    CellAddress::new(row, column)
}

impl RangeAddress {
    fn single_cell_from_cell(cell: CellAddress) -> Result<Self, AddressParseError> {
        Ok(Self {
            start: cell,
            end: cell,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::excel::address::{
        CellAddress, RangeAddress, cells_address, column_label_to_index, index_to_column_label,
        parse_cell_address, parse_range_address,
    };

    #[test]
    fn converts_column_labels_to_indexes() {
        assert_eq!(column_label_to_index("A").unwrap(), 1);
        assert_eq!(column_label_to_index("Z").unwrap(), 26);
        assert_eq!(column_label_to_index("AA").unwrap(), 27);
        assert_eq!(column_label_to_index("AZ").unwrap(), 52);
        assert_eq!(column_label_to_index("XFD").unwrap(), 16384);
        assert_eq!(column_label_to_index("bc").unwrap(), 55);
    }

    #[test]
    fn converts_indexes_to_column_labels() {
        assert_eq!(index_to_column_label(1).unwrap(), "A");
        assert_eq!(index_to_column_label(26).unwrap(), "Z");
        assert_eq!(index_to_column_label(27).unwrap(), "AA");
        assert_eq!(index_to_column_label(52).unwrap(), "AZ");
        assert_eq!(index_to_column_label(16384).unwrap(), "XFD");
    }

    #[test]
    fn parses_single_cell_addresses() {
        assert_eq!(
            parse_cell_address("A1").unwrap(),
            CellAddress { row: 1, column: 1 }
        );
        assert_eq!(
            parse_cell_address("bc23").unwrap(),
            CellAddress {
                row: 23,
                column: 55
            }
        );
    }

    #[test]
    fn parses_rectangular_range_addresses() {
        assert_eq!(
            parse_range_address("A1:B5").unwrap(),
            RangeAddress {
                start: CellAddress { row: 1, column: 1 },
                end: CellAddress { row: 5, column: 2 },
            }
        );
        assert_eq!(
            parse_range_address("C3").unwrap(),
            RangeAddress {
                start: CellAddress { row: 3, column: 3 },
                end: CellAddress { row: 3, column: 3 },
            }
        );
    }

    #[test]
    fn creates_cells_addresses_with_one_based_indexes() {
        assert_eq!(
            cells_address(4, 2).unwrap(),
            CellAddress { row: 4, column: 2 }
        );
    }

    #[test]
    fn rejects_invalid_addresses() {
        assert!(parse_cell_address("").is_err());
        assert!(parse_cell_address("A").is_err());
        assert!(parse_cell_address("1A").is_err());
        assert!(parse_cell_address("A0").is_err());
        assert!(parse_range_address("A1:B2:C3").is_err());
        assert!(cells_address(0, 1).is_err());
        assert!(column_label_to_index("A1").is_err());
        assert!(index_to_column_label(0).is_err());
    }
}
