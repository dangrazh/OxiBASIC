use crate::bytecode::module::BytecodeModule;
use crate::runtime::reference_cell::ReferenceCell;
use crate::runtime::value::Value;
use crate::semantic::types::TypeSymbol;
use crate::vm::{VmError, VmResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrayDimension {
    pub lower: i32,
    pub upper: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrayState {
    Unallocated,
    Erased,
    Allocated,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArrayValue {
    pub element_type: TypeSymbol,
    pub element_object_class: Option<String>,
    pub state: ArrayState,
    pub dimensions: Vec<ArrayDimension>,
    pub elements: Vec<ReferenceCell>,
    compact_bytes: Option<Vec<u8>>,
}

impl ArrayValue {
    pub fn unallocated(element_type: TypeSymbol) -> Self {
        Self {
            element_type,
            element_object_class: None,
            state: ArrayState::Unallocated,
            dimensions: Vec::new(),
            elements: Vec::new(),
            compact_bytes: None,
        }
    }

    pub fn unallocated_udt(element_type: TypeSymbol, object_class: String) -> Self {
        Self {
            element_type,
            element_object_class: Some(object_class),
            state: ArrayState::Unallocated,
            dimensions: Vec::new(),
            elements: Vec::new(),
            compact_bytes: None,
        }
    }

    pub fn from_compact_bytes(bytes: Vec<u8>) -> Self {
        let byte_count = bytes.len();
        let dimensions = if byte_count == 0 {
            vec![ArrayDimension {
                lower: 0,
                upper: -1,
            }]
        } else {
            vec![ArrayDimension {
                lower: 0,
                upper: byte_count as i32 - 1,
            }]
        };
        Self {
            element_type: TypeSymbol::Integer,
            element_object_class: None,
            state: ArrayState::Allocated,
            dimensions,
            elements: Vec::new(),
            compact_bytes: Some(bytes),
        }
    }

    pub fn erase(&mut self) {
        self.state = ArrayState::Erased;
        self.dimensions.clear();
        self.elements.clear();
        self.compact_bytes = None;
    }

    pub fn from_values(element_type: TypeSymbol, values: Vec<Value>) -> Self {
        let dimensions = if values.is_empty() {
            vec![ArrayDimension {
                lower: 0,
                upper: -1,
            }]
        } else {
            vec![ArrayDimension {
                lower: 0,
                upper: values.len() as i32 - 1,
            }]
        };
        let elements = values.into_iter().map(ReferenceCell::new).collect();
        Self {
            element_type,
            element_object_class: None,
            state: ArrayState::Allocated,
            dimensions,
            elements,
            compact_bytes: None,
        }
    }

    pub fn from_dimensions_and_values(
        element_type: TypeSymbol,
        dimensions: Vec<ArrayDimension>,
        values: Vec<Value>,
    ) -> VmResult<Self> {
        validate_redim_dimensions(&dimensions)?;
        let expected_len = total_len(&dimensions);
        if expected_len != values.len() {
            return Err(VmError::runtime(format!(
                "array payload length {} did not match bounds length {}",
                values.len(),
                expected_len
            )));
        }
        Ok(Self {
            element_type,
            element_object_class: None,
            state: ArrayState::Allocated,
            dimensions,
            elements: values.into_iter().map(ReferenceCell::new).collect(),
            compact_bytes: None,
        })
    }

    pub fn redim(
        &mut self,
        bounds: &[(i32, i32)],
        preserve: bool,
        module: Option<&BytecodeModule>,
    ) -> VmResult<()> {
        if bounds.is_empty() {
            return Err(VmError::runtime("ReDim requires at least one bound"));
        }

        let new_dimensions = bounds
            .iter()
            .map(|(lower, upper)| ArrayDimension {
                lower: *lower,
                upper: *upper,
            })
            .collect::<Vec<_>>();
        validate_redim_dimensions(&new_dimensions)?;
        let total_len = total_len(&new_dimensions);
        let new_elements = (0..total_len)
            .map(|_| self.default_element(module))
            .collect::<Vec<_>>();

        let current_state = self.state;
        let current_dimensions = self.dimensions.clone();
        let current_elements = self.elements.clone();

        if preserve && current_state == ArrayState::Allocated {
            validate_preserve_shape(&current_dimensions, &new_dimensions)?;
            copy_preserved_elements(
                &current_dimensions,
                &current_elements,
                &new_dimensions,
                &new_elements,
            )?;
        }

        self.state = ArrayState::Allocated;
        self.dimensions = new_dimensions;
        self.elements = new_elements;
        self.compact_bytes = None;
        Ok(())
    }

    pub fn lbound(&self, dimension: usize) -> VmResult<i32> {
        self.ensure_allocated()?;
        self.dimensions
            .get(dimension)
            .map(|dim| dim.lower)
            .ok_or_else(|| {
                VmError::runtime(format!("array dimension {} out of range", dimension + 1))
            })
    }

    pub fn ubound(&self, dimension: usize) -> VmResult<i32> {
        self.ensure_allocated()?;
        self.dimensions
            .get(dimension)
            .map(|dim| dim.upper)
            .ok_or_else(|| {
                VmError::runtime(format!("array dimension {} out of range", dimension + 1))
            })
    }

    pub fn cell(&self, indices: &[i32]) -> VmResult<ReferenceCell> {
        let linear = linear_index_for_dims(&self.dimensions, indices)?;
        if let Some(bytes) = &self.compact_bytes {
            let value = bytes
                .get(linear)
                .map(|&b| Value::Integer(i32::from(b)))
                .ok_or_else(|| VmError::runtime("array index out of range"))?;
            return Ok(ReferenceCell::new(value));
        }
        self.elements
            .get(linear)
            .cloned()
            .ok_or_else(|| VmError::runtime("array index out of range"))
    }

    pub fn value_at(&self, indices: &[i32]) -> VmResult<Value> {
        let linear = linear_index_for_dims(&self.dimensions, indices)?;
        if let Some(bytes) = &self.compact_bytes {
            return bytes
                .get(linear)
                .map(|&b| Value::Integer(i32::from(b)))
                .ok_or_else(|| VmError::runtime("array index out of range"));
        }
        self.elements
            .get(linear)
            .map(ReferenceCell::get)
            .ok_or_else(|| VmError::runtime("array index out of range"))
    }

    pub fn linear_cell(&self, index: usize) -> VmResult<ReferenceCell> {
        self.ensure_allocated()?;
        if let Some(bytes) = &self.compact_bytes {
            let value = bytes
                .get(index)
                .map(|&b| Value::Integer(i32::from(b)))
                .ok_or_else(|| VmError::runtime("array index out of range"))?;
            return Ok(ReferenceCell::new(value));
        }
        self.elements
            .get(index)
            .cloned()
            .ok_or_else(|| VmError::runtime("array index out of range"))
    }

    pub fn linear_value_at(&self, index: usize) -> VmResult<Value> {
        self.ensure_allocated()?;
        if let Some(bytes) = &self.compact_bytes {
            return bytes
                .get(index)
                .map(|&b| Value::Integer(i32::from(b)))
                .ok_or_else(|| VmError::runtime("array index out of range"));
        }
        self.elements
            .get(index)
            .map(ReferenceCell::get)
            .ok_or_else(|| VmError::runtime("array index out of range"))
    }

    pub fn len(&self) -> usize {
        if self.state == ArrayState::Allocated {
            if let Some(bytes) = &self.compact_bytes {
                return bytes.len();
            }
            self.elements.len()
        } else {
            0
        }
    }

    pub fn values(&self) -> Vec<Value> {
        if self.state == ArrayState::Allocated {
            if let Some(bytes) = &self.compact_bytes {
                return bytes
                    .iter()
                    .map(|&b| Value::Integer(i32::from(b)))
                    .collect();
            }
            self.elements.iter().map(ReferenceCell::get).collect()
        } else {
            Vec::new()
        }
    }

    pub fn compact_bytes(&self) -> Option<&[u8]> {
        self.compact_bytes.as_deref()
    }

    fn default_element(&self, module: Option<&BytecodeModule>) -> ReferenceCell {
        if self.element_type == TypeSymbol::UserDefined {
            if let Some(class_name) = &self.element_object_class {
                if let Some(module) = module {
                    if let Ok(record) =
                        crate::runtime::record::instantiate_record(module, class_name)
                    {
                        return ReferenceCell::new(Value::Record(record));
                    }
                }
            }
        }
        ReferenceCell::new(Value::default_for_type(self.element_type))
    }

    fn ensure_allocated(&self) -> VmResult<()> {
        if self.state == ArrayState::Allocated {
            Ok(())
        } else {
            Err(VmError::runtime("array is not allocated"))
        }
    }
}

fn validate_redim_dimensions(_dimensions: &[ArrayDimension]) -> VmResult<()> {
    Ok(())
}

fn validate_preserve_shape(current: &[ArrayDimension], next: &[ArrayDimension]) -> VmResult<()> {
    if current.len() != next.len() {
        return Err(VmError::runtime(
            "ReDim Preserve cannot change the number of dimensions",
        ));
    }
    if current.is_empty() {
        return Ok(());
    }
    for (index, (old, new)) in current.iter().zip(next.iter()).enumerate() {
        if old.lower != new.lower {
            return Err(VmError::runtime(
                "ReDim Preserve cannot change a lower bound",
            ));
        }
        if index + 1 < current.len() && (old.upper != new.upper) {
            return Err(VmError::runtime(
                "ReDim Preserve can only change the upper bound of the last dimension",
            ));
        }
    }
    Ok(())
}

fn copy_preserved_elements(
    current_dimensions: &[ArrayDimension],
    current_elements: &[ReferenceCell],
    new_dimensions: &[ArrayDimension],
    new_elements: &[ReferenceCell],
) -> VmResult<()> {
    if current_dimensions.is_empty() {
        return Ok(());
    }

    let overlap_dimensions = current_dimensions
        .iter()
        .zip(new_dimensions.iter())
        .map(|(old, new)| ArrayDimension {
            lower: old.lower.max(new.lower),
            upper: old.upper.min(new.upper),
        })
        .collect::<Vec<_>>();

    if overlap_dimensions.iter().any(|dim| dim.upper < dim.lower) {
        return Ok(());
    }

    let mut indices = overlap_dimensions
        .iter()
        .map(|dim| dim.lower)
        .collect::<Vec<_>>();
    loop {
        let old_linear = linear_index_for_dims(current_dimensions, &indices)?;
        let new_linear = linear_index_for_dims(new_dimensions, &indices)?;
        new_elements[new_linear].set(current_elements[old_linear].get());

        if !advance_indices(&mut indices, &overlap_dimensions) {
            break;
        }
    }
    Ok(())
}

fn advance_indices(indices: &mut [i32], dimensions: &[ArrayDimension]) -> bool {
    for position in (0..indices.len()).rev() {
        if indices[position] < dimensions[position].upper {
            indices[position] += 1;
            for reset in position + 1..indices.len() {
                indices[reset] = dimensions[reset].lower;
            }
            return true;
        }
    }
    false
}

fn linear_index_for_dims(dimensions: &[ArrayDimension], indices: &[i32]) -> VmResult<usize> {
    if dimensions.is_empty() {
        return Err(VmError::runtime("array is not allocated"));
    }
    if indices.len() != dimensions.len() {
        return Err(VmError::runtime(format!(
            "expected {} indices but got {}",
            dimensions.len(),
            indices.len()
        )));
    }

    let mut stride = 1usize;
    let mut offset = 0usize;
    for (index, dimension) in indices.iter().zip(dimensions.iter()).rev() {
        if *index < dimension.lower || *index > dimension.upper {
            return Err(VmError::runtime("array index out of range"));
        }
        offset += ((*index - dimension.lower) as usize) * stride;
        stride *= (dimension.upper - dimension.lower + 1) as usize;
    }

    Ok(offset)
}

fn total_len(dimensions: &[ArrayDimension]) -> usize {
    dimensions.iter().fold(1usize, |total, dimension| {
        total * (dimension.upper - dimension.lower + 1).max(0) as usize
    })
}

#[cfg(test)]
mod tests {
    use super::{ArrayState, ArrayValue};
    use crate::runtime::value::Value;
    use crate::semantic::types::TypeSymbol;

    #[test]
    fn preserve_copies_multidimensional_overlap() {
        let mut array = ArrayValue::unallocated(TypeSymbol::Long);
        array.redim(&[(1, 2), (1, 2)], false, None).unwrap();
        array.cell(&[1, 1]).unwrap().set(Value::Long(11));
        array.cell(&[1, 2]).unwrap().set(Value::Long(12));
        array.cell(&[2, 1]).unwrap().set(Value::Long(21));
        array.cell(&[2, 2]).unwrap().set(Value::Long(22));

        array.redim(&[(1, 2), (1, 3)], true, None).unwrap();

        assert_eq!(array.cell(&[1, 1]).unwrap().get(), Value::Long(11));
        assert_eq!(array.cell(&[1, 2]).unwrap().get(), Value::Long(12));
        assert_eq!(array.cell(&[2, 1]).unwrap().get(), Value::Long(21));
        assert_eq!(array.cell(&[2, 2]).unwrap().get(), Value::Long(22));
        assert_eq!(array.cell(&[1, 3]).unwrap().get(), Value::Long(0));
    }

    #[test]
    fn preserve_rejects_non_last_dimension_changes() {
        let mut array = ArrayValue::unallocated(TypeSymbol::Long);
        array.redim(&[(1, 2), (1, 2)], false, None).unwrap();
        let error = array.redim(&[(1, 3), (1, 2)], true, None).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("can only change the upper bound of the last dimension")
        );
    }

    #[test]
    fn erase_marks_array_unallocated_again() {
        let mut array = ArrayValue::from_values(TypeSymbol::Long, vec![Value::Long(1)]);
        array.erase();
        assert_eq!(array.state, ArrayState::Erased);
        assert!(array.lbound(0).is_err());
    }

    #[test]
    fn empty_literal_array_keeps_zero_length_bounds() {
        let array = ArrayValue::from_values(TypeSymbol::Variant, Vec::new());
        assert_eq!(array.state, ArrayState::Allocated);
        assert_eq!(array.lbound(0).unwrap(), 0);
        assert_eq!(array.ubound(0).unwrap(), -1);
        assert_eq!(array.len(), 0);
    }
}
