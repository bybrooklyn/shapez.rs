//! Differential test: which buildings and variants are available for a set
//! of rewards (`MetaBuilding.getIsUnlocked` and `getAvailableVariants`),
//! against REAL upstream code. Fixture: `tools/oracle/gen_unlock_fixture.mjs`.

use serde_json::Value;
use shapez_sim::building::MetaBuilding;
use shapez_sim::hub_goals::HubGoals;
use shapez_sim::levels::Reward;

#[test]
fn unlocks_and_variants_match_upstream() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/unlock_oracle.json"
    ))
    .expect("fixture");
    let fixture: Value = serde_json::from_str(&text).expect("json");
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() > 30);
    for (i, case) in cases.iter().enumerate() {
        let mut goals = HubGoals::new(1);
        for r in case["rewards"].as_array().expect("rewards") {
            let name = r.as_str().expect("reward name");
            goals
                .gained_rewards
                .push(Reward::from_name(name).unwrap_or_else(|| panic!("reward {name}")));
        }
        for (id, want) in case["buildings"].as_object().expect("buildings") {
            let meta = MetaBuilding::from_id(id).unwrap_or_else(|| panic!("building {id}"));
            assert_eq!(
                meta.is_unlocked(&goals),
                want["unlocked"].as_bool().expect("bool"),
                "case {i}: {id} unlocked"
            );
            let got: Vec<&str> = meta
                .available_variants(&goals)
                .iter()
                .map(|v| v.name())
                .collect();
            let want: Vec<&str> = want["variants"]
                .as_array()
                .expect("variants")
                .iter()
                .map(|v| v.as_str().expect("variant"))
                .collect();
            assert_eq!(got, want, "case {i}: {id} variants");
        }
    }
}
