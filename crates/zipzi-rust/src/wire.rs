//! Versioned little-endian playback assets. Check sizes and layout before allocation.
use crate::{clip::Data, RigClip, Status};
use zipzi_contract::binary_wire::{Reader, WireError, WireRead, WireWrite, MAX_BYTES};

const MAGIC: &[u8; 8] = b"ZIPZIR\x01\0";
pub(crate) fn invalid(msg: &str) -> Status {
    Status::error("INVALID_RUNTIME_CLIP", msg)
}
fn error(e: WireError) -> Status {
    invalid(e.0)
}
fn checked(bytes: &[u8]) -> Result<(), WireError> {
    let mut input = Reader::new(bytes)?;
    if Data::input_cost(&mut input)? > MAX_BYTES {
        return Err(WireError("Runtime clip exceeds memory limit"));
    }
    input.finish()
}
impl RigClip {
    /// Write a versioned clip. Host-managed texture files are stored separately.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Status> {
        let mut bytes = Vec::from(*MAGIC);
        bytes.extend_from_slice(&Data::SIGNATURE.to_le_bytes());
        self.data().encode(&mut bytes).map_err(error)?;
        checked(&bytes[24..]).map_err(error)?;
        Ok(bytes)
    }
    /// Load a single precompiled motion without opening an authoring project.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Status> {
        if !bytes.starts_with(MAGIC) || bytes.get(8..24) != Some(&Data::SIGNATURE.to_le_bytes()[..])
        {
            return Err(invalid("Unsupported runtime clip version or schema"));
        }
        let payload = &bytes[24..];
        checked(payload).map_err(error)?;
        let mut reader = Reader::new(payload).map_err(error)?;
        let data = Data::decode(&mut reader).map_err(error)?;
        reader.finish().map_err(error)?;
        Self::from_data(data)
    }
}
