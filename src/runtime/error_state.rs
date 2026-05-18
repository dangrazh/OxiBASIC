#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrorState {
    pub number: i64,
    pub description: String,
}

impl ErrorState {
    pub fn clear(&mut self) {
        self.number = 0;
        self.description.clear();
    }

    pub fn set(&mut self, number: i64, description: impl Into<String>) {
        self.number = number;
        self.description = description.into();
    }
}
