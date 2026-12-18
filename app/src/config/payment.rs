//! `config/payment.php`: the two providers' credentials and the fee bearer.
//!
//! Only the parts the channel resolver reads are here: `gateways.midtrans.server_key` and
//! `gateways.ipaymu.api_key` / `.va`. The checkout half of the section lands with the providers.

use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Payment {
    #[env("MIDTRANS_SERVER_KEY")]
    pub midtrans_server_key: Option<String>,

    #[env("IPAYMU_API_KEY")]
    pub ipaymu_api_key: Option<String>,

    #[env("IPAYMU_VA_KEY")]
    pub ipaymu_va: Option<String>,
}

impl Payment {
    /// `PaymentGatewayCredentialChecker`'s inputs.
    pub fn credentials(&self) -> core_billing::payment_gateway::channels::GatewayCredentials {
        core_billing::payment_gateway::channels::GatewayCredentials {
            midtrans_server_key: self.midtrans_server_key.clone(),
            ipaymu_api_key: self.ipaymu_api_key.clone(),
            ipaymu_va: self.ipaymu_va.clone(),
        }
    }
}
