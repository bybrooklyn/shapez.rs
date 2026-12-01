//! Items that travel on belts and through buildings.
//!
//! Ports upstream `base_item.js`, `items/{shape,color,boolean}_item.js`,
//! `item_registry.js` and `item_resolver.js` (logic only; drawing lives in the
//! future render crate).
//!
//! Upstream represents items as singleton objects: one `ColorItem` per color,
//! two `BooleanItem`s, and one `ShapeItem` per shape key (cached by the
//! `ShapeDefinitionManager`). Identity therefore coincides with value equality,
//! which is what [`Item`]'s derived `PartialEq` provides. `Item` is `Copy` and
//! allocation-free (a [`Shape`] is a fixed-size value), which is what the belt
//! hot path needs.

use crate::color::Color;
use crate::shape::Shape;

/// `item.getItemType()` / `item._type`: "shape" | "color" | "boolean".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemType {
    Shape,
    Color,
    Boolean,
}

impl ItemType {
    pub fn name(self) -> &'static str {
        match self {
            ItemType::Shape => "shape",
            ItemType::Color => "color",
            ItemType::Boolean => "boolean",
        }
    }

    pub fn from_name(name: &str) -> Option<ItemType> {
        Some(match name {
            "shape" => ItemType::Shape,
            "color" => ItemType::Color,
            "boolean" => ItemType::Boolean,
            _ => return None,
        })
    }
}

/// A game item: shape, color, or wire boolean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Item {
    Shape(Shape),
    Color(Color),
    /// `BooleanItem.value` is stored as 0/1 upstream.
    Boolean(bool),
}

/// Error from [`Item::resolve`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveItemError {
    UnknownType(String),
    InvalidData(String),
}

impl Item {
    pub fn item_type(&self) -> ItemType {
        match self {
            Item::Shape(_) => ItemType::Shape,
            Item::Color(_) => ItemType::Color,
            Item::Boolean(_) => ItemType::Boolean,
        }
    }

    /// `BaseItem.equals`: same type and `equalsImpl` (shape hash, color, or
    /// boolean value).
    pub fn equals(&self, other: &Item) -> bool {
        self == other
    }

    /// `getAsCopyableKey()`: shape short key, color name, or "1"/"0".
    pub fn as_copyable_key(&self) -> String {
        match self {
            Item::Shape(s) => s.to_short_key(),
            Item::Color(c) => c.name().to_string(),
            Item::Boolean(v) => if *v { "1" } else { "0" }.to_string(),
        }
    }

    /// The registry id used as `$` in serialized items (`ShapeItem.getId()`
    /// etc.): "shape", "color", "boolean_item".
    pub fn registry_id(&self) -> &'static str {
        match self {
            Item::Shape(_) => "shape",
            Item::Color(_) => "color",
            Item::Boolean(_) => "boolean_item",
        }
    }

    /// `itemResolverSingleton(root, { $: id, data })`: turns a serialized item
    /// back into an item. `data` is the shape short key, the color name, or the
    /// boolean as a number (truthy = true).
    pub fn resolve(registry_id: &str, data: &ItemData<'_>) -> Result<Item, ResolveItemError> {
        match registry_id {
            "boolean_item" => match data {
                ItemData::Number(n) => Ok(Item::Boolean(*n != 0.0 && !n.is_nan())),
                ItemData::Text(_) => Err(ResolveItemError::InvalidData(
                    "boolean expects a number".into(),
                )),
            },
            "shape" => match data {
                ItemData::Text(key) => Shape::parse(key)
                    .map(Item::Shape)
                    .map_err(|e| ResolveItemError::InvalidData(format!("{e:?}"))),
                ItemData::Number(_) => {
                    Err(ResolveItemError::InvalidData("shape expects a key".into()))
                }
            },
            "color" => match data {
                ItemData::Text(name) => Color::from_name(name)
                    .map(Item::Color)
                    .ok_or_else(|| ResolveItemError::InvalidData(format!("unknown color {name}"))),
                ItemData::Number(_) => {
                    Err(ResolveItemError::InvalidData("color expects a name".into()))
                }
            },
            other => Err(ResolveItemError::UnknownType(other.to_string())),
        }
    }
}

/// The `data` half of a serialized item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ItemData<'a> {
    Text(&'a str),
    Number(f64),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_round_trips() {
        let shape = Item::resolve("shape", &ItemData::Text("CuCuCuCu")).unwrap();
        assert_eq!(shape.item_type(), ItemType::Shape);
        assert_eq!(shape.as_copyable_key(), "CuCuCuCu");
        let red = Item::resolve("color", &ItemData::Text("red")).unwrap();
        assert_eq!(red, Item::Color(Color::Red));
        assert_eq!(red.as_copyable_key(), "red");
        assert_eq!(
            Item::resolve("boolean_item", &ItemData::Number(1.0)).unwrap(),
            Item::Boolean(true)
        );
        assert_eq!(
            Item::resolve("boolean_item", &ItemData::Number(0.0)).unwrap(),
            Item::Boolean(false)
        );
        assert!(Item::resolve("nope", &ItemData::Number(0.0)).is_err());
        assert!(Item::resolve("color", &ItemData::Text("magenta")).is_err());
    }

    #[test]
    fn equality_is_type_and_value() {
        let a = Item::resolve("shape", &ItemData::Text("CuCuCuCu")).unwrap();
        let b = Item::resolve("shape", &ItemData::Text("CuCuCuCu")).unwrap();
        let c = Item::resolve("shape", &ItemData::Text("RuRuRuRu")).unwrap();
        assert!(a.equals(&b));
        assert!(!a.equals(&c));
        assert!(!Item::Color(Color::Red).equals(&Item::Boolean(true)));
    }
}
