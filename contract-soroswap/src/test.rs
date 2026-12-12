#![cfg(test)]

use crate::contract::{MuggleDex, MuggleDexClient};
use soroban_sdk::{
    contract, contractimpl, symbol_short, testutils::Address as _,
    token::{StellarAssetClient, TokenClient},
    vec, Address, Env, Vec,
};

// A single local contract implements both the router and the pair. Its token
// balances are the reserves, and the fixed 2:1 quote makes path errors visible.
#[contract]
struct MockRouter;

#[contractimpl]
impl MockRouter {
    pub fn __constructor(env: Env, factory: Address, path: Vec<Address>) {
        env.storage().instance().set(&symbol_short!("factory"), &factory);
        env.storage().instance().set(&symbol_short!("path"), &path);
    }

    pub fn get_amounts_out(env: Env, factory: Address, amount: i128, path: Vec<Address>) -> Vec<i128> {
        assert_eq!(env.storage().instance().get(&symbol_short!("factory")), Some(factory));
        assert_eq!(path, Self::path(&env));
        vec![&env, amount, amount * 2]
    }

    pub fn router_pair_for(env: Env, input: Address, output: Address) -> Address {
        assert_eq!(vec![&env, input, output], Self::path(&env));
        env.current_contract_address()
    }

    pub fn get_reserves(env: Env) -> (i128, i128) {
        let path = Self::path(&env);
        let pair = env.current_contract_address();
        (
            TokenClient::new(&env, &path.first().unwrap()).balance(&pair),
            TokenClient::new(&env, &path.last().unwrap()).balance(&pair),
        )
    }

    pub fn router_get_amount_out(amount: i128, reserve_in: i128, reserve_out: i128) -> i128 {
        assert!(reserve_in > 0 && reserve_out >= amount * 2);
        amount * 2
    }

    pub fn swap_exact_tokens_for_tokens(
        env: Env,
        amount: i128,
        minimum: i128,
        path: Vec<Address>,
        recipient: Address,
        deadline: u64,
    ) -> Vec<i128> {
        assert_eq!(path, Self::path(&env));
        assert!(deadline >= env.ledger().timestamp());
        let output = amount * 2;
        assert_eq!(minimum, output - output * 50 / 10_000);
        let pair = env.current_contract_address();
        TokenClient::new(&env, &path.first().unwrap()).transfer(&recipient, &pair, &amount);
        TokenClient::new(&env, &path.last().unwrap()).transfer(&pair, &recipient, &output);
        vec![&env, amount, output]
    }

    fn path(env: &Env) -> Vec<Address> {
        env.storage().instance().get(&symbol_short!("path")).unwrap()
    }
}

#[test]
fn test_full_flow() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let customer = Address::generate(&env);
    let merchant = Address::generate(&env);
    let factory = Address::generate(&env);
    let input = env.register_stellar_asset_contract_v2(admin.clone()).address();
    let output = env.register_stellar_asset_contract_v2(admin.clone()).address();
    let router = env.register(MockRouter, (factory.clone(), vec![&env, input.clone(), output.clone()]));
    let dex = env.register(MuggleDex, ());
    let client = MuggleDexClient::new(&env, &dex);
    client.initialize(&router, &factory, &admin, &None);
    let config = client.get_config();
    assert_eq!(config.router, router);
    assert_eq!(config.factory, factory);

    let amount = 5_000_000_i128;
    let reserve = 100_000_000_i128;
    let input_admin = StellarAssetClient::new(&env, &input);
    input_admin.mint(&customer, &(amount * 2));
    input_admin.mint(&router, &reserve);
    StellarAssetClient::new(&env, &output).mint(&router, &reserve);

    let expected = client.get_expected_amount(&amount, &input, &output);
    assert_eq!(expected, 10_000_000);
    let deadline = env.ledger().sequence() + 100;
    let actual = client.swap(&customer, &merchant, &amount, &input, &output, &deadline);
    assert_eq!(actual, expected);

    let sent = TokenClient::new(&env, &input);
    let received = TokenClient::new(&env, &output);
    assert_eq!(sent.balance(&customer), amount);
    assert_eq!(sent.balance(&router), reserve + amount);
    assert_eq!(received.balance(&router), reserve - expected);
    assert_eq!(received.balance(&merchant), expected);
    assert_eq!(sent.balance(&dex), 0);
    assert_eq!(received.balance(&dex), 0);
}
