//! Operation types for the collaborative scene graph protocol.
//!
//! Defines the vocabulary of changes that can be applied to the scene:
//! adding/removing entities and updating individual component fields.

use serde::{Deserialize, Serialize};

use crate::clock::HLC;
use crate::scene_graph::EntityComponents;

pub type EntityId = uuid::Uuid;

/// Operations that can be applied to the collaborative scene graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Operation {
    AddEntity {
        entity_id: EntityId,
        components: EntityComponents,
    },
    RemoveEntity {
        entity_id: EntityId,
    },
    UpdateComponent {
        entity_id: EntityId,
        component: ComponentUpdate,
        timestamp: HLC,
    },
}

/// Granular updates for individual component fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ComponentUpdate {
    // Transform
    TransformX(f64),
    TransformY(f64),
    Rotation(f64),
    ScaleX(f64),
    ScaleY(f64),
    // Physics
    Mass(f64),
    Restitution(f64),
    VelocityX(f64),
    VelocityY(f64),
    IsStatic(bool),
    // Visual
    Shape(Shape),
    Color(String),
    Width(f64),
    Height(f64),
    Radius(f64),
    // Meta
    Name(String),
}

/// Visual shape types.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Circle,
    Rect,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_operation_serialization_roundtrip() {
        let op = Operation::AddEntity {
            entity_id: uuid::Uuid::new_v4(),
            components: EntityComponents::default(),
        };
        let json = serde_json::to_string(&op).unwrap();
        let decoded: Operation = serde_json::from_str(&json).unwrap();
        match decoded {
            Operation::AddEntity { entity_id: _, .. } => {}
            _ => panic!("Wrong variant"),
        }
    }

    #[test]
    fn test_component_update_variants() {
        let updates = vec![
            ComponentUpdate::TransformX(1.0),
            ComponentUpdate::Name("test".into()),
            ComponentUpdate::Shape(Shape::Circle),
            ComponentUpdate::IsStatic(true),
        ];
        for u in updates {
            let json = serde_json::to_string(&u).unwrap();
            let _: ComponentUpdate = serde_json::from_str(&json).unwrap();
        }
    }
}
