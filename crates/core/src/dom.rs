use crate::{Color3, Error, Id, Result, Value};
use glam::{Affine3A, Vec3};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone)]
pub struct Instance {
    pub class: String,
    pub name: String,
    pub parent: Option<Id>,
    pub children: Vec<Id>,
    /// Only properties that have been set. Names use the public Roblox spelling (`Size`, `CFrame`,
    /// `Color`).
    pub props: HashMap<String, Value>,
    pub attributes: BTreeMap<String, Value>,
}

/// The instance tree. The root is always `DataModel` (`game`).
#[derive(Debug, Clone)]
pub struct Dom {
    items: HashMap<Id, Instance>,
    next: u32,
    root: Id,
}

impl Default for Dom {
    fn default() -> Self {
        let mut dom = Self {
            items: HashMap::new(),
            next: 0,
            root: Id(0),
        };
        dom.root = dom.create("DataModel");
        dom
    }
}

impl Dom {
    pub fn root(&self) -> Id {
        self.root
    }

    /// Create an instance without a parent. Does not check the class name; that is the job of the
    /// `script` crate.
    pub fn create(&mut self, class: &str) -> Id {
        let id = Id(self.next);
        self.next += 1;
        let item = Instance {
            class: class.into(),
            name: class.into(),
            parent: None,
            children: vec![],
            props: HashMap::new(),
            attributes: BTreeMap::new(),
        };
        self.items.insert(id, item);
        id
    }

    /// All instances, including those without a parent; the order is not fixed.
    pub fn iter(&self) -> impl Iterator<Item = (Id, &Instance)> {
        self.items.iter().map(|(id, i)| (*id, i))
    }

    pub fn try_get(&self, id: Id) -> Option<&Instance> {
        self.items.get(&id)
    }

    /// Panics when `id` has been destroyed; use `try_get` for ids from user scripts.
    pub fn get(&self, id: Id) -> &Instance {
        &self.items[&id]
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut Instance> {
        self.items.get_mut(&id)
    }

    pub fn set_parent(&mut self, id: Id, parent: Option<Id>) -> Result<()> {
        if let Some(p) = parent {
            if p == id || self.is_descendant(p, id) {
                return Err(Error::new(format!(
                    "{} cannot be a child of itself",
                    self.full_name(id)
                )));
            }
            if !self.items.contains_key(&p) {
                return Err(Error::new("The parent has been destroyed (Destroy)"));
            }
        }
        if let Some(old) = self.items.get(&id).and_then(|i| i.parent)
            && let Some(o) = self.items.get_mut(&old)
        {
            o.children.retain(|c| *c != id);
        }
        let item = self
            .items
            .get_mut(&id)
            .ok_or_else(|| Error::new("The instance has been destroyed (Destroy)"))?;
        item.parent = parent;
        if let Some(p) = parent {
            self.items.get_mut(&p).unwrap().children.push(id);
        }
        Ok(())
    }

    pub fn destroy(&mut self, id: Id) {
        if id == self.root || !self.items.contains_key(&id) {
            return;
        }
        let _ = self.set_parent(id, None);
        for gone in self.descendants(id).into_iter().chain([id]) {
            self.items.remove(&gone);
        }
    }

    /// All descendants, a parent always before its children.
    pub fn descendants(&self, id: Id) -> Vec<Id> {
        let mut out = vec![];
        let mut stack: Vec<Id> = self
            .items
            .get(&id)
            .map(|i| i.children.iter().rev().copied().collect())
            .unwrap_or_default();
        while let Some(next) = stack.pop() {
            out.push(next);
            stack.extend(self.items[&next].children.iter().rev());
        }
        out
    }

    pub fn is_descendant(&self, id: Id, ancestor: Id) -> bool {
        let mut at = self.items.get(&id).and_then(|i| i.parent);
        while let Some(p) = at {
            if p == ancestor {
                return true;
            }
            at = self.items.get(&p).and_then(|i| i.parent);
        }
        false
    }

    pub fn find_child(&self, id: Id, name: &str) -> Option<Id> {
        self.items
            .get(&id)?
            .children
            .iter()
            .copied()
            .find(|c| self.items[c].name == name)
    }

    pub fn child_of_class(&self, id: Id, class: &str) -> Option<Id> {
        self.items
            .get(&id)?
            .children
            .iter()
            .copied()
            .find(|c| self.items[c].class == class)
    }

    /// A service such as `Workspace` or `Lighting`; created if it does not exist yet.
    pub fn service(&mut self, class: &str) -> Id {
        if let Some(id) = self.child_of_class(self.root, class) {
            return id;
        }
        let id = self.create(class);
        let root = self.root;
        self.set_parent(id, Some(root))
            .expect("the root always exists");
        id
    }

    pub fn full_name(&self, id: Id) -> String {
        let mut names = vec![];
        let mut at = Some(id);
        while let Some(i) = at
            .filter(|i| *i != self.root)
            .and_then(|i| self.items.get(&i))
        {
            names.push(i.name.as_str());
            at = i.parent;
        }
        names.reverse();
        names.join(".")
    }

    pub fn set(&mut self, id: Id, prop: &str, value: Value) {
        if let Some(item) = self.items.get_mut(&id) {
            item.props.insert(prop.into(), value);
        }
    }

    pub fn prop(&self, id: Id, name: &str) -> Option<&Value> {
        self.items.get(&id)?.props.get(name)
    }

    // Typed readers for the `sim` crate: a missing or wrongly typed value becomes `default`.
    pub fn number(&self, id: Id, name: &str, default: f32) -> f32 {
        if let Some(Value::Number(v)) = self.prop(id, name) {
            *v as f32
        } else {
            default
        }
    }
    pub fn bool(&self, id: Id, name: &str, default: bool) -> bool {
        if let Some(Value::Bool(v)) = self.prop(id, name) {
            *v
        } else {
            default
        }
    }
    pub fn vec3(&self, id: Id, name: &str, default: Vec3) -> Vec3 {
        if let Some(Value::Vector3(v)) = self.prop(id, name) {
            *v
        } else {
            default
        }
    }
    pub fn color(&self, id: Id, name: &str, default: Color3) -> Color3 {
        if let Some(Value::Color3(v)) = self.prop(id, name) {
            *v
        } else {
            default
        }
    }
    pub fn cframe(&self, id: Id, name: &str) -> Affine3A {
        if let Some(Value::CFrame(v)) = self.prop(id, name) {
            *v
        } else {
            Affine3A::IDENTITY
        }
    }
    pub fn text(&self, id: Id, name: &str) -> &str {
        if let Some(Value::String(v)) = self.prop(id, name) {
            v
        } else {
            ""
        }
    }
    pub fn enum_name(&self, id: Id, name: &str) -> &str {
        if let Some(Value::Enum(v)) = self.prop(id, name) {
            &v.name
        } else {
            ""
        }
    }
    pub fn reference(&self, id: Id, name: &str) -> Option<Id> {
        if let Some(Value::Ref(v)) = self.prop(id, name) {
            v.filter(|i| self.items.contains_key(i))
        } else {
            None
        }
    }
}
