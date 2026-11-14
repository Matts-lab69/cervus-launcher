use crate::domain::errors::DomainError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct GameId(uuid::Uuid);

impl GameId {
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        uuid::Uuid::parse_str(value)
            .map(Self)
            .map_err(|_| DomainError::InvalidName)
    }

    pub fn new(value: impl AsRef<str>) -> Result<Self, DomainError> {
        let value = value.as_ref();
        if value.trim().is_empty() {
            return Err(DomainError::InvalidName);
        }
        if let Ok(id) = uuid::Uuid::parse_str(value) {
            return Ok(Self(id));
        }
        let mut bytes = [0u8; 16];
        for (index, byte) in value.bytes().enumerate() {
            let slot = index % 16;
            bytes[slot] = bytes[slot].wrapping_mul(31).wrapping_add(byte);
        }
        bytes[6] = (bytes[6] & 0x0f) | 0x50;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Ok(Self(uuid::Uuid::from_bytes(bytes)))
    }
    pub fn random() -> Self {
        Self(uuid::Uuid::new_v4())
    }
    pub fn as_uuid(&self) -> uuid::Uuid {
        self.0
    }
    pub fn as_str(&self) -> String {
        self.0.to_string()
    }
    pub fn is_empty(&self) -> bool {
        false
    }
}
impl std::fmt::Display for GameId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct LibraryId(String);
impl LibraryId {
    pub fn default_library() -> Self {
        Self("default".to_owned())
    }
    pub fn new(value: impl Into<String>) -> Result<Self, DomainError> {
        let value = value.into();
        if value.trim().is_empty() {
            Err(DomainError::InvalidLibrary)
        } else {
            Ok(Self(value))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}
impl std::fmt::Display for LibraryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
