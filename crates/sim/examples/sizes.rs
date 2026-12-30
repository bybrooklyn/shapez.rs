fn main() {
    use std::mem::size_of;
    println!("Entity {}", size_of::<shapez_sim::entity::Entity>());
    println!(
        "ItemProcessor {}",
        size_of::<shapez_sim::item_processor::ItemProcessor>()
    );
    println!(
        "ItemEjector {}",
        size_of::<shapez_sim::entity::ItemEjector>()
    );
    println!(
        "EjectorSlot {}",
        size_of::<shapez_sim::entity::EjectorSlot>()
    );
    println!("BeltPath {}", size_of::<shapez_sim::belt::BeltPath>());
    println!("Item {}", size_of::<shapez_sim::Item>());
}
