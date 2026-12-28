//! The `Instance` userdata: member access, tree, Clone, Destroy, and attributes.

use crate::meta::{self, Kind, Prop};
use crate::types::{from_lua_as, to_lua, wrong};
use crate::virtuals::{self, Group};
use crate::{State, fail, sched, state};
use mlua::{
    FromLua, Function, IntoLua, IntoLuaMulti, Lua, LuaString, MetaMethod, MultiValue, Table,
    UserData, UserDataFields, UserDataMethods,
};
use panggung_core::glam::Vec2;
use panggung_core::{Id, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub struct Inst {
    pub id: Id,
    /// Userdata collected by the GC is recorded here so that a destroyed instance can really be
    /// removed from `Dom` once no script holds it.
    trash: Rc<RefCell<Vec<Id>>>,
}

impl Drop for Inst {
    fn drop(&mut self) {
        self.trash.borrow_mut().push(self.id);
    }
}

/// An Instance as a function argument.
#[derive(Clone, Copy)]
pub struct I(pub Id);

impl FromLua for I {
    fn from_lua(v: mlua::Value, _: &Lua) -> mlua::Result<Self> {
        if let mlua::Value::UserData(u) = &v
            && let Ok(i) = u.borrow::<Inst>()
        {
            return Ok(I(i.id));
        }
        if v.is_nil() {
            return Err(fail(
                "needs an Instance, got nil. Call methods with a colon, for example part:Destroy()",
            ));
        }
        Err(wrong(&v, "Instance"))
    }
}

impl IntoLua for I {
    fn into_lua(self, lua: &Lua) -> mlua::Result<mlua::Value> {
        state(lua).instance(lua, self.0)
    }
}

#[derive(Clone)]
pub enum Member {
    Prop(Rc<Prop>, Group),
    /// True = an event that never fires in this tool.
    Event(&'static str, bool),
    Method(Function),
}

impl State {
    /// The userdata for this id; always the same object while a script still holds it.
    pub fn instance(&self, lua: &Lua, id: Id) -> mlua::Result<mlua::Value> {
        let found: mlua::Value = self.instances.raw_get(id.0)?;
        if !found.is_nil() {
            return Ok(found);
        }
        if self.shared.borrow().dom.try_get(id).is_none() {
            return Ok(mlua::Value::Nil);
        }
        let u = mlua::Value::UserData(lua.create_userdata(Inst {
            id,
            trash: self.trash.clone(),
        })?);
        self.instances.raw_set(id.0, &u)?;
        Ok(u)
    }

    pub fn list(&self, lua: &Lua, ids: impl IntoIterator<Item = Id>) -> mlua::Result<Table> {
        let t = lua.create_table()?;
        for id in ids {
            t.raw_push(self.instance(lua, id)?)?;
        }
        Ok(t)
    }

    pub fn class_of(&self, id: Id) -> mlua::Result<String> {
        self.shared
            .borrow()
            .dom
            .try_get(id)
            .map(|i| i.class.clone())
            .ok_or_else(|| fail("This instance has been removed"))
    }

    pub fn label(&self, id: Id) -> String {
        let shared = self.shared.borrow();
        match shared.dom.try_get(id) {
            Some(i) => format!("{} \"{}\"", i.class, shared.dom.full_name(id)),
            None => "A removed instance".into(),
        }
    }

    pub fn member(&self, class: &str, key: &str) -> mlua::Result<Option<Member>> {
        if let Some(m) = self.members.borrow().get(class).and_then(|c| c.get(key)) {
            return Ok(Some(m.clone()));
        }
        let found = if let Some(p) = meta::prop(class, key) {
            let group = virtuals::group(class, p.name);
            Some(Member::Prop(Rc::new(p), group))
        } else if let Some((name, silent)) = meta::event(class, key) {
            Some(Member::Event(name, silent))
        } else {
            self.method(class, key)?.map(Member::Method)
        };
        if let Some(m) = &found {
            self.members
                .borrow_mut()
                .entry(class.into())
                .or_default()
                .insert(key.into(), m.clone());
        }
        Ok(found)
    }

    fn method(&self, class: &str, key: &str) -> mlua::Result<Option<Function>> {
        let methods = self.methods.borrow();
        let mut at = meta::class(class);
        while let Some(c) = at {
            if let Some(t) = methods.get::<Option<Table>>(c.name)?
                && let Some(f) = t.get::<Option<Function>>(key)?
            {
                return Ok(Some(f));
            }
            at = c.superclass.and_then(meta::class);
        }
        Ok(None)
    }

    pub fn unknown(&self, id: Id, class: &str, key: &str) -> mlua::Error {
        let mut names: Vec<String> = ["Name", "Parent", "ClassName"]
            .iter()
            .chain(&meta::prop_names(class))
            .map(|n| n.to_string())
            .collect();
        for c in std::iter::successors(meta::class(class), |c| c.superclass.and_then(meta::class)) {
            if let Ok(Some(t)) = self.methods.borrow().get::<Option<Table>>(c.name) {
                names.extend(t.pairs::<String, mlua::Value>().flatten().map(|p| p.0));
            }
        }
        names.sort();
        let hint = meta::suggest(key, names.iter().map(String::as_str));
        fail(format!(
            "'{key}' is not a property, method, or child of {}{hint}",
            self.label(id)
        ))
    }

    pub fn get_prop(&self, lua: &Lua, id: Id, p: &Prop, group: Group) -> mlua::Result<mlua::Value> {
        if let Kind::Unsupported(why) = p.kind {
            return Err(fail(format!("{} is not supported yet: {why}", p.name)));
        }
        if p.read_only
            && let Some(hint) = meta::unknown_value(p.name)
        {
            return Err(fail(format!(
                "{} is not computed by this tool; {hint}",
                p.name
            )));
        }
        let v = self.value(id, p, group)?;
        match (p.kind, &v) {
            (Kind::BrickColor, Value::Color3(c)) => {
                crate::types::Brick(crate::types::nearest_brick(*c)).into_lua(lua)
            }
            (Kind::Font, Value::String(text)) => crate::types::Face::parse(text).into_lua(lua),
            (Kind::Rect, Value::String(text)) => {
                let n: Vec<f32> = text
                    .split(',')
                    .filter_map(|n| n.trim().parse().ok())
                    .collect();
                let at = |i: usize| n.get(i).copied().unwrap_or(0.0);
                let (min, max) = (Vec2::new(at(0), at(1)), Vec2::new(at(2), at(3)));
                crate::types::Box2(min, max).into_lua(lua)
            }
            _ => to_lua(lua, &v),
        }
    }

    /// The current value, or the Roblox default when it was never set.
    pub fn value(&self, id: Id, p: &Prop, group: Group) -> mlua::Result<Value> {
        if group != Group::None
            && let Some(v) = virtuals::get(self, id, p.name, group)?
        {
            return Ok(v);
        }
        Ok(self
            .shared
            .borrow()
            .dom
            .prop(id, p.name)
            .unwrap_or(&p.default)
            .clone())
    }

    /// The only way to change a property: used by scripts, tweens, and Timeline.
    pub fn set_value(
        &self,
        lua: &Lua,
        id: Id,
        p: &Prop,
        group: Group,
        v: Value,
    ) -> mlua::Result<()> {
        if group != Group::None && virtuals::set(self, lua, id, p.name, group, &v)? {
            return Ok(());
        }
        self.write(lua, id, p.name, v, &p.default)
    }

    /// Store and announce if the value really changed.
    pub fn write(
        &self,
        lua: &Lua,
        id: Id,
        name: &str,
        v: Value,
        default: &Value,
    ) -> mlua::Result<()> {
        let enabled;
        {
            let dom = &mut self.shared.borrow_mut().dom;
            let old = dom.prop(id, name);
            if old == Some(&v) {
                return Ok(());
            }
            let same = old.is_none() && *default == v;
            enabled = name == "Disabled" && v == Value::Bool(false);
            if v == Value::Nil {
                if let Some(i) = dom.get_mut(id) {
                    i.props.remove(name);
                }
            } else {
                dom.set(id, name, v);
            }
            if same {
                return Ok(());
            }
        }
        if enabled {
            self.activate(lua, &[id]);
        }
        self.changed(lua, id, name)?;
        for other in virtuals::derived(name) {
            self.changed(lua, id, other)?;
        }
        Ok(())
    }

    pub fn changed(&self, lua: &Lua, id: Id, name: &str) -> mlua::Result<()> {
        if !self.queue_has(id) {
            return Ok(());
        }
        self.fire(id, &format!("prop:{name}"), || Ok(MultiValue::new()))?;
        self.fire(id, "Changed", || {
            // `Changed` on NumberValue and its relatives sends the value, not the property name.
            let class = self.class_of(id)?;
            if name == "Value" && meta::is_a(&class, "ValueBase") {
                let v = self
                    .shared
                    .borrow()
                    .dom
                    .prop(id, name)
                    .cloned()
                    .unwrap_or(Value::Nil);
                return to_lua(lua, &v)?.into_lua_multi(lua);
            }
            name.into_lua_multi(lua)
        })
    }

    pub fn reparent(&self, lua: &Lua, id: Id, parent: Option<Id>) -> mlua::Result<()> {
        if self.dying.borrow().contains(&id) {
            return Err(fail("Parent is locked: this instance has been destroyed"));
        }
        if parent.is_some_and(|p| self.dying.borrow().contains(&p)) {
            return Err(fail("The new parent has been destroyed"));
        }
        let (old, moved, was_inside) = {
            let dom = &self.shared.borrow().dom;
            let i = dom
                .try_get(id)
                .ok_or_else(|| fail("This instance has been removed"))?;
            if i.parent == parent {
                return Ok(());
            }
            if id == dom.root() || (i.parent == Some(dom.root()) && meta::is_service(&i.class)) {
                return Err(fail(format!("The Parent of {} cannot be changed", i.name)));
            }
            let mut moved = vec![id];
            moved.extend(dom.descendants(id));
            (i.parent, moved, dom.is_descendant(id, dom.root()))
        };
        for up in self.lineage(old) {
            self.tell_moved(lua, up, "DescendantRemoving", &moved)?;
        }
        self.shared
            .borrow_mut()
            .dom
            .set_parent(id, parent)
            .map_err(fail)?;
        if let Some(old) = old {
            self.fire(old, "ChildRemoved", || I(id).into_lua_multi(lua))?;
        }
        if let Some(new) = parent {
            self.fire(new, "ChildAdded", || I(id).into_lua_multi(lua))?;
        }
        for up in self.lineage(parent) {
            self.tell_moved(lua, up, "DescendantAdded", &moved)?;
        }
        let new_parent = |lua: &Lua| parent.map(I).into_lua(lua);
        for m in &moved {
            self.fire(*m, "AncestryChanged", || {
                (I(id), new_parent(lua)?).into_lua_multi(lua)
            })?;
        }
        self.changed(lua, id, "Parent")?;
        let is_inside = {
            let dom = &self.shared.borrow().dom;
            dom.is_descendant(id, dom.root())
        };
        if was_inside != is_inside {
            for m in &moved {
                for tag in self.tags(*m) {
                    self.tell_tag(lua, *m, &tag, is_inside)?;
                }
            }
        }
        if is_inside {
            self.activate(lua, &moved);
        }
        Ok(())
    }

    fn lineage(&self, from: Option<Id>) -> Vec<Id> {
        let dom = &self.shared.borrow().dom;
        std::iter::successors(from, |id| dom.try_get(*id).and_then(|i| i.parent)).collect()
    }

    fn tell_moved(&self, lua: &Lua, to: Id, event: &str, moved: &[Id]) -> mlua::Result<()> {
        if self.has_listener(to, event) {
            for m in moved {
                self.fire(to, event, || I(*m).into_lua_multi(lua))?;
            }
        }
        Ok(())
    }

    pub fn destroy(&self, lua: &Lua, id: Id) -> mlua::Result<()> {
        if self.dying.borrow().contains(&id) {
            return Ok(());
        }
        let all = {
            let dom = &self.shared.borrow().dom;
            let Some(i) = dom.try_get(id) else {
                return Ok(());
            };
            if id == dom.root() || (i.parent == Some(dom.root()) && meta::is_service(&i.class)) {
                return Err(fail(format!("{} cannot be destroyed", i.name)));
            }
            let mut all = vec![id];
            all.extend(dom.descendants(id));
            all
        };
        for d in &all {
            self.fire(*d, "Destroying", || Ok(MultiValue::new()))?;
        }
        self.reparent(lua, id, None)?;
        for d in all {
            self.stop_media(d);
            self.disconnect_all(d);
            let _ = self.shared.borrow_mut().dom.set_parent(d, None);
            self.dying.borrow_mut().insert(d);
            self.trash.borrow_mut().push(d);
        }
        Ok(())
    }

    /// Remove instances that were destroyed and are no longer held by a script.
    pub fn sweep(&self) -> mlua::Result<()> {
        let gone = std::mem::take(&mut *self.trash.borrow_mut());
        let mut dying = self.dying.borrow_mut();
        let mut meshes = HashSet::new();
        for id in gone {
            if !self.instances.raw_get::<mlua::Value>(id.0)?.is_nil() {
                continue;
            }
            if dying.remove(&id) {
                self.live.set(self.live.get().saturating_sub(1));
                self.started.borrow_mut().remove(&id);
                let dom = &mut self.shared.borrow_mut().dom;
                let mesh = dom.text(id, "MeshId");
                if mesh.starts_with("edit:") {
                    meshes.insert(mesh.to_string());
                }
                dom.destroy(id);
            } else {
                self.sweep_tween(id);
            }
        }
        self.drop_meshes(meshes);
        Ok(())
    }

    /// Copy a tree; references between its members are redirected to their copies.
    pub fn clone_tree(&self, id: Id) -> Option<Id> {
        let mut shared = self.shared.borrow_mut();
        let dom = &mut shared.dom;
        let mut map = HashMap::new();
        for old in std::iter::once(id).chain(dom.descendants(id)) {
            let item = dom.get(old).clone();
            let parent = item.parent.and_then(|p| map.get(&p).copied());
            // Children of an instance that is not copied are skipped too.
            if (old != id && parent.is_none())
                || item.props.get("Archivable") == Some(&Value::Bool(false))
                || matches!(item.class.as_str(), "AnimationTrack" | "Tween")
            {
                continue;
            }
            let new = dom.create(&item.class);
            map.insert(old, new);
            if let Some(i) = dom.get_mut(new) {
                i.name = item.name;
                i.attributes = item.attributes;
                // The `_` prefix marks one-time commands for `sim`, not scene data.
                i.props = item
                    .props
                    .into_iter()
                    .filter(|(k, _)| !k.starts_with('_'))
                    .collect();
            }
            if let Some(p) = parent {
                let _ = dom.set_parent(new, Some(p));
            }
        }
        for new in map.values() {
            if let Some(i) = dom.get_mut(*new) {
                for v in i.props.values_mut() {
                    if let Value::Ref(Some(r)) = v
                        && let Some(to) = map.get(r)
                    {
                        *r = *to;
                    }
                }
            }
        }
        map.get(&id).copied()
    }

    pub fn tags(&self, id: Id) -> Vec<String> {
        let shared = self.shared.borrow();
        shared
            .dom
            .text(id, "Tags")
            .split('\n')
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect()
    }

    pub fn tell_tag(&self, lua: &Lua, id: Id, tag: &str, added: bool) -> mlua::Result<()> {
        let Some(service) = self.find_service("CollectionService") else {
            return Ok(());
        };
        let kind = if added { "added" } else { "removed" };
        self.fire(service, &format!("tag-{kind}:{tag}"), || {
            I(id).into_lua_multi(lua)
        })
    }

    pub fn find_service(&self, name: &str) -> Option<Id> {
        let shared = self.shared.borrow();
        shared.dom.child_of_class(shared.dom.root(), name)
    }

    fn set_index(&self, lua: &Lua, id: Id, key: &str, v: mlua::Value) -> mlua::Result<()> {
        let context = |e: mlua::Error| {
            let shared = self.shared.borrow();
            let class = shared.dom.try_get(id).map_or("", |i| i.class.as_str());
            fail(format!("{class}.{key}: {}", crate::errors::message(&e)))
        };
        match key {
            "Name" => {
                let Value::String(name) = from_lua_as(&v, Kind::String, lua).map_err(context)?
                else {
                    return Ok(());
                };
                let changed = match self.shared.borrow_mut().dom.get_mut(id) {
                    Some(i) if i.name != name => {
                        i.name = name;
                        true
                    }
                    _ => false,
                };
                return if changed {
                    self.changed(lua, id, "Name")
                } else {
                    Ok(())
                };
            }
            "Parent" => {
                let parent = Option::<I>::from_lua(v, lua).map_err(context)?;
                return self.reparent(lua, id, parent.map(|p| p.0));
            }
            "ClassName" => return Err(fail("ClassName is read-only")),
            _ => {}
        }
        let class = self.class_of(id)?;
        let (p, group) = match self.member(&class, key)? {
            Some(Member::Prop(p, group)) => (p, group),
            Some(Member::Event(..)) => {
                return Err(fail(format!(
                    "{key} is a signal; use :Connect(function() ... end)"
                )));
            }
            None if class == "BindableFunction" && key == "OnInvoke" => {
                let set: Function = self.helpers.borrow().get("setInvoke")?;
                return set.call((I(id), v));
            }
            Some(Member::Method(_)) => {
                return Err(fail(format!("{key} is a method and cannot be assigned")));
            }
            None => return Err(self.unknown(id, &class, key)),
        };
        if p.read_only {
            return Err(fail(format!("{class}.{} is read-only", p.name)));
        }
        let value =
            if v.is_nil() && p.default == Value::Nil && !matches!(p.kind, Kind::Unsupported(_)) {
                Value::Nil
            } else {
                from_lua_as(&v, p.kind, lua).map_err(context)?
            };
        if let (Kind::Content, Value::String(text)) = (p.kind, &value) {
            self.load_content(p.name, text).map_err(context)?;
        }
        if value != p.default
            && let Some((name, hint)) = meta::ignored(&class).find(|(n, _)| *n == p.name)
        {
            self.warn_once(meta::ignored_message(&class, name, hint));
        }
        if p.kind == Kind::Font {
            // `gui` uses FontFace only when Font does not name another font.
            let unknown = meta::enum_by_name("Font", "Unknown").map_err(fail)?;
            self.write(lua, id, "Font", Value::Enum(unknown), &Value::Nil)?;
        }
        self.set_value(lua, id, &p, group, value)
    }
}

impl UserData for Inst {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Instance");
    }

    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Index, |lua, this, key: LuaString| {
            let (st, id, key) = (state(lua), this.id, key.to_str()?);
            let key: &str = &key;
            match key {
                "Name" => {
                    let shared = st.shared.borrow();
                    return shared.dom.try_get(id).map(|i| i.name.as_str()).into_lua(lua);
                }
                "Parent" | "parent" => {
                    let parent = st.shared.borrow().dom.try_get(id).and_then(|i| i.parent);
                    return parent.map(I).into_lua(lua);
                }
                "ClassName" => return st.class_of(id)?.into_lua(lua),
                _ => {}
            }
            let class = st.class_of(id)?;
            // `game.Lighting` always exists in Roblox even if it was never touched.
            if class == "DataModel" && meta::is_service(key) {
                let service = st.shared.borrow_mut().dom.service(key);
                return st.instance(lua, service);
            }
            match st.member(&class, key)? {
                Some(Member::Prop(p, group)) => {
                    if class == "Players" && p.name == "LocalPlayer" {
                        st.warn_once("Players.LocalPlayer is always nil: a video scene has no players. Build your own character in Workspace".into());
                    }
                    return st.get_prop(lua, id, &p, group);
                }
                Some(Member::Method(f)) => return f.into_lua(lua),
                Some(Member::Event(name, silent)) => {
                    if silent {
                        st.warn_once(format!(
                            "{class}.{name} never fires in this tool: there are no players, input, or touch detection"
                        ));
                    }
                    return sched::signal(lua, id, name);
                }
                None => {}
            }
            let child = st.shared.borrow().dom.find_child(id, key);
            match child {
                Some(c) => st.instance(lua, c),
                None if class == "Tween" && key == "TweenInfo" => crate::anim::tween_info(lua, id),
                None => Err(st.unknown(id, &class, key)),
            }
        });
        m.add_meta_method(
            MetaMethod::NewIndex,
            |lua, this, (key, v): (LuaString, mlua::Value)| {
                state(lua).set_index(lua, this.id, &key.to_str()?, v)
            },
        );
        m.add_meta_method(MetaMethod::ToString, |lua, this, ()| {
            let st = state(lua);
            let shared = st.shared.borrow();
            Ok(shared
                .dom
                .try_get(this.id)
                .map_or_else(String::new, |i| i.name.clone()))
        });
    }
}
