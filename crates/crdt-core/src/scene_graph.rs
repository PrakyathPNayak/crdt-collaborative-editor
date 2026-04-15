//! Collaborative scene graph built on CRDT primitives.
//!
//! The scene is an [`ORMap`] of entities, where each entity is composed of
//! CRDT-backed component groups (Transform, Physics, Visual, Meta).
//! Every field uses a [`LWWRegister`] for independent conflict resolution.

use serde::{Deserialize, Serialize};

use crate::clock::HLC;
use crate::lww_register::LWWRegister;
use crate::merge::CrdtMerge;
use crate::operation::Shape;
use crate::or_map::ORMap;

pub type EntityId = uuid::Uuid;

// ── Component structs ──────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transform {
    pub x: LWWRegister<f64>,
    pub y: LWWRegister<f64>,
    pub rotation: LWWRegister<f64>,
    pub scale_x: LWWRegister<f64>,
    pub scale_y: LWWRegister<f64>,
}

impl Transform {
    pub fn new(clock: HLC) -> Self {
        Self {
            x: LWWRegister::new(0.0, clock),
            y: LWWRegister::new(0.0, clock),
            rotation: LWWRegister::new(0.0, clock),
            scale_x: LWWRegister::new(1.0, clock),
            scale_y: LWWRegister::new(1.0, clock),
        }
    }
}

impl CrdtMerge for Transform {
    fn merge(&mut self, other: &Self) {
        self.x.merge(&other.x);
        self.y.merge(&other.y);
        self.rotation.merge(&other.rotation);
        self.scale_x.merge(&other.scale_x);
        self.scale_y.merge(&other.scale_y);
    }
}

impl PartialEq for Transform {
    fn eq(&self, other: &Self) -> bool {
        self.x == other.x
            && self.y == other.y
            && self.rotation == other.rotation
            && self.scale_x == other.scale_x
            && self.scale_y == other.scale_y
    }
}
impl Eq for Transform {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Physics {
    pub mass: LWWRegister<f64>,
    pub restitution: LWWRegister<f64>,
    pub velocity_x: LWWRegister<f64>,
    pub velocity_y: LWWRegister<f64>,
    pub is_static: LWWRegister<bool>,
}

impl Physics {
    pub fn new(clock: HLC) -> Self {
        Self {
            mass: LWWRegister::new(1.0, clock),
            restitution: LWWRegister::new(0.5, clock),
            velocity_x: LWWRegister::new(0.0, clock),
            velocity_y: LWWRegister::new(0.0, clock),
            is_static: LWWRegister::new(false, clock),
        }
    }
}

impl CrdtMerge for Physics {
    fn merge(&mut self, other: &Self) {
        self.mass.merge(&other.mass);
        self.restitution.merge(&other.restitution);
        self.velocity_x.merge(&other.velocity_x);
        self.velocity_y.merge(&other.velocity_y);
        self.is_static.merge(&other.is_static);
    }
}

impl PartialEq for Physics {
    fn eq(&self, other: &Self) -> bool {
        self.mass == other.mass
            && self.restitution == other.restitution
            && self.velocity_x == other.velocity_x
            && self.velocity_y == other.velocity_y
            && self.is_static == other.is_static
    }
}
impl Eq for Physics {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Visual {
    pub shape: LWWRegister<Shape>,
    pub color: LWWRegister<String>,
    pub width: LWWRegister<f64>,
    pub height: LWWRegister<f64>,
    pub radius: LWWRegister<f64>,
}

impl Visual {
    pub fn new(clock: HLC) -> Self {
        Self {
            shape: LWWRegister::new(Shape::Rect, clock),
            color: LWWRegister::new("#ffffff".to_string(), clock),
            width: LWWRegister::new(50.0, clock),
            height: LWWRegister::new(50.0, clock),
            radius: LWWRegister::new(25.0, clock),
        }
    }
}

impl CrdtMerge for Visual {
    fn merge(&mut self, other: &Self) {
        self.shape.merge(&other.shape);
        self.color.merge(&other.color);
        self.width.merge(&other.width);
        self.height.merge(&other.height);
        self.radius.merge(&other.radius);
    }
}

impl PartialEq for Visual {
    fn eq(&self, other: &Self) -> bool {
        self.shape == other.shape
            && self.color == other.color
            && self.width == other.width
            && self.height == other.height
            && self.radius == other.radius
    }
}
impl Eq for Visual {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    pub name: LWWRegister<String>,
}

impl Meta {
    pub fn new(name: String, clock: HLC) -> Self {
        Self {
            name: LWWRegister::new(name, clock),
        }
    }
}

impl CrdtMerge for Meta {
    fn merge(&mut self, other: &Self) {
        self.name.merge(&other.name);
    }
}

impl PartialEq for Meta {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}
impl Eq for Meta {}

// ── Entity ─────────────────────────────────────────────────────

/// A scene entity composed of CRDT-backed components.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entity {
    pub transform: Transform,
    pub physics: Physics,
    pub visual: Visual,
    pub meta: Meta,
}

impl Entity {
    pub fn new(name: String, clock: HLC) -> Self {
        Self {
            transform: Transform::new(clock),
            physics: Physics::new(clock),
            visual: Visual::new(clock),
            meta: Meta::new(name, clock),
        }
    }
}

impl CrdtMerge for Entity {
    fn merge(&mut self, other: &Self) {
        self.transform.merge(&other.transform);
        self.physics.merge(&other.physics);
        self.visual.merge(&other.visual);
        self.meta.merge(&other.meta);
    }
}

impl PartialEq for Entity {
    fn eq(&self, other: &Self) -> bool {
        self.transform == other.transform
            && self.physics == other.physics
            && self.visual == other.visual
            && self.meta == other.meta
    }
}
impl Eq for Entity {}

// ── Default EntityComponents (used in operations) ──────────────

/// Serializable snapshot of entity components for initial add operations.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntityComponents {
    pub name: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub shape: Option<Shape>,
    pub color: Option<String>,
}

// ── Scene ──────────────────────────────────────────────────────

/// The collaborative scene graph: an ORMap of entities keyed by EntityId.
pub type Scene = ORMap<EntityId, Entity>;

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn make_hlc(wall_time: u64, counter: u32, replica_id: u64) -> HLC {
        HLC {
            wall_time,
            counter,
            replica_id,
        }
    }

    #[test]
    fn test_entity_new() {
        let clock = make_hlc(100, 0, 1);
        let entity = Entity::new("test".into(), clock);
        assert_eq!(*entity.meta.name.get(), "test");
        assert_eq!(*entity.transform.x.get(), 0.0);
        assert_eq!(*entity.transform.scale_x.get(), 1.0);
    }

    #[test]
    fn test_entity_merge() {
        let clock1 = make_hlc(100, 0, 1);
        let clock2 = make_hlc(200, 0, 2);

        let mut e1 = Entity::new("entity".into(), clock1);
        let mut e2 = Entity::new("entity".into(), clock1);

        e1.transform.x.set(10.0, clock2);
        e2.transform.y.set(20.0, clock2);

        e1.merge(&e2);
        assert_eq!(*e1.transform.x.get(), 10.0);
        assert_eq!(*e1.transform.y.get(), 20.0);
    }

    #[test]
    fn test_scene_add_and_get() {
        let mut scene = Scene::new();
        let id = Uuid::new_v4();
        let clock = make_hlc(100, 0, 1);
        let entity = Entity::new("box".into(), clock);
        scene.insert(id, entity, clock);
        assert!(scene.get(&id).is_some());
        assert_eq!(*scene.get(&id).unwrap().meta.name.get(), "box");
    }

    #[test]
    fn test_scene_remove() {
        let mut scene = Scene::new();
        let id = Uuid::new_v4();
        let clock1 = make_hlc(100, 0, 1);
        let clock2 = make_hlc(200, 0, 1);
        let entity = Entity::new("box".into(), clock1);
        scene.insert(id, entity, clock1);
        scene.remove(&id, clock2);
        assert!(scene.get(&id).is_none());
    }

    #[test]
    fn test_scene_merge_commutativity() {
        let id = Uuid::new_v4();

        let mut s1 = Scene::new();
        let clock1 = make_hlc(100, 0, 1);
        s1.insert(id, Entity::new("obj".into(), clock1), clock1);

        let mut s2 = Scene::new();
        let clock2 = make_hlc(200, 0, 2);
        let mut e2 = Entity::new("obj".into(), clock1);
        e2.transform.x.set(50.0, clock2);
        s2.insert(id, e2, clock1);

        let mut a = s1.clone();
        a.merge(&s2);

        let mut b = s2.clone();
        b.merge(&s1);

        assert_eq!(a, b);
    }

    #[test]
    fn test_concurrent_entity_updates() {
        let id = Uuid::new_v4();
        let init_clock = make_hlc(100, 0, 1);

        let mut s1 = Scene::new();
        s1.insert(id, Entity::new("shared".into(), init_clock), init_clock);

        let mut s2 = s1.clone();

        let clock_r1 = make_hlc(200, 0, 1);
        let clock_r2 = make_hlc(200, 0, 2);

        s1.get_mut(&id).unwrap().transform.x.set(10.0, clock_r1);
        s2.get_mut(&id).unwrap().transform.x.set(20.0, clock_r2);

        s1.merge(&s2);
        // replica_id 2 > 1, so its value wins when wall_time and counter are equal
        assert_eq!(*s1.get(&id).unwrap().transform.x.get(), 20.0);
    }
}
