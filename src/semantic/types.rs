use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeSymbol {
    Void,
    Any,
    Variant,
    Integer,
    Long,
    Single,
    Double,
    Date,
    Currency,
    Decimal,
    String,
    Boolean,
    Array,
    Object,
    UserDefined,
}

impl TypeSymbol {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "variant" => Some(Self::Variant),
            "byte" => Some(Self::Integer),
            "integer" => Some(Self::Integer),
            "long" => Some(Self::Long),
            "longptr" | "longlong" => Some(Self::Long),
            "single" => Some(Self::Single),
            "double" => Some(Self::Double),
            "date" => Some(Self::Date),
            "currency" => Some(Self::Currency),
            "decimal" => Some(Self::Decimal),
            "string" => Some(Self::String),
            "boolean" => Some(Self::Boolean),
            "object" => Some(Self::Object),
            _ => None,
        }
    }

    pub fn is_numeric(self) -> bool {
        matches!(
            self,
            Self::Integer
                | Self::Long
                | Self::Single
                | Self::Double
                | Self::Currency
                | Self::Decimal
        )
    }

    pub fn is_scalar_coercible(self) -> bool {
        matches!(
            self,
            Self::Variant
                | Self::Integer
                | Self::Long
                | Self::Single
                | Self::Double
                | Self::Date
                | Self::Currency
                | Self::Decimal
                | Self::String
                | Self::Boolean
        )
    }

    pub fn is_assignable_from(self, source: Self) -> bool {
        self == source
            || self == Self::Any
            || source == Self::Any
            || self == Self::Variant
            || source == Self::Variant
            || (self.is_numeric() && source.is_numeric())
            || (self == Self::Date
                && matches!(
                    source,
                    Self::String | Self::Integer | Self::Long | Self::Single | Self::Double
                ))
            || (self.is_numeric() && matches!(source, Self::String | Self::Boolean))
            || (self == Self::Boolean && source.is_numeric())
            || (self == Self::Boolean && source == Self::String)
            || (self == Self::String
                && matches!(
                    source,
                    Self::Integer
                        | Self::Long
                        | Self::Single
                        | Self::Double
                        | Self::Date
                        | Self::Currency
                        | Self::Decimal
                        | Self::Boolean
                ))
            || (self == Self::Object && source == Self::Object)
            || (self == Self::UserDefined && source == Self::UserDefined)
            || self == Self::Array
            || source == Self::Array
    }

    pub fn common_numeric(left: Self, right: Self) -> Option<Self> {
        if !left.is_numeric() || !right.is_numeric() {
            return None;
        }

        let rank = |ty| match ty {
            Self::Integer => 0,
            Self::Long => 1,
            Self::Single => 2,
            Self::Double => 3,
            Self::Currency => 4,
            Self::Decimal => 5,
            _ => -1,
        };

        Some(if rank(left) >= rank(right) {
            left
        } else {
            right
        })
    }
}

impl fmt::Display for TypeSymbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Void => "Void",
            Self::Any => "Any",
            Self::Variant => "Variant",
            Self::Integer => "Integer",
            Self::Long => "Long",
            Self::Single => "Single",
            Self::Double => "Double",
            Self::Date => "Date",
            Self::Currency => "Currency",
            Self::Decimal => "Decimal",
            Self::String => "String",
            Self::Boolean => "Boolean",
            Self::Array => "Array",
            Self::Object => "Object",
            Self::UserDefined => "UserDefined",
        };

        f.write_str(text)
    }
}
