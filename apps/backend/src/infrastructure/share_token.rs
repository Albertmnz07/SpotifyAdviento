use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::application::calendar::ShareTokenGenerator;
use crate::domain::calendar::ShareLink;

#[derive(Debug, Default, Clone, Copy)]
pub struct CsprngShareTokenGenerator;

impl ShareTokenGenerator for CsprngShareTokenGenerator {
    fn generate(&self) -> ShareLink {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("OS CSPRNG must provide 128 bits of entropy");
        let encoded = URL_SAFE_NO_PAD.encode(bytes);
        ShareLink::parse(&encoded).expect("128-bit base64url token is always 22 valid characters")
    }
}
