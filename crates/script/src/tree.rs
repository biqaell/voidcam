//! Tree, attribute, and tag functions used by the `Instance` methods in the prelude.

use crate::instance::{I, Member};
use crate::types::{guess, to_lua, type_name, wrong};
use crate::{State, fail, meta, sched, state, virtuals};
use mlua::{IntoLuaMulti, Lua, MultiValue, Table};
use panggung_core::{Dom, Id, Value};

fn walk(st: &State, id: Id, recursive: bool, test: impl Fn(&Dom, Id) -> bool) -> Option<I> {
    let dom = &st.shared.borrow().dom;
    let list = if recursive {
        dom.descendants(id)
    } else {
        dom.try_get(id)?.children.clone()
    };
    list.into_iter().find(|c| test(dom, *c)).map(I)
}

fn ancestor(st: &State, id: Id, test: impl Fn(&panggung_core::Instance) -> bool) -> Option<I> {
    let dom = &st.shared.borrow().dom;
    let mut at = dom.try_get(id)?.parent;
    while let Some(p) = at {
        let i = dom.try_get(p)?;
        if test(i) {
            return Some(I(p));
        }
        at = i.parent;
    }
    None
}

pub fn install(lua: &Lua, r: &Table) -> mlua::Result<()> {
    macro_rules! add {
        ($name:literal, |$lua:ident, $st:ident, $args:pat_param => $ty:ty| $body:expr) => {
            r.set(
                $name,
                lua.create_function(|$lua, $args: $ty| {
                    let $st = state($lua);
                    $body
                })?,
            )?;
        };
    }
    let t = lua.create_table()?;
    t.set(
        "new",
        lua.create_function(|lua, (class, parent): (mlua::Value, Option<I>)| {
            let mlua::Value::String(class) = &class else {
                return Err(fail(format!(
                    "Instance.new needs a class name, got {}",
                    type_name(&class)
                )));
            };
            let class = class.to_str()?;
            meta::check_creatable(&class).map_err(fail)?;
            let st = state(lua);
            st.count_new(1)?;
            let id = st.shared.borrow_mut().dom.create(&class);
            virtuals::seed(&mut st.shared.borrow_mut().dom, id, &class);
            let u = st.instance(lua, id)?;
            if let Some(p) = parent {
                st.reparent(lua, id, Some(p.0))?;
            }
            Ok(u)
        })?,
    )?;
    lua.globals().set("Instance", t)?;

    add!("find", |_l, st, (i, name, deep) => (I, String, Option<bool>)| {
        Ok(walk(&st, i.0, deep.unwrap_or(false), |d, c| d.get(c).name == name))
    });
    add!("findClass", |_l, st, (i, class) => (I, String)| {
        Ok(walk(&st, i.0, false, |d, c| d.get(c).class == class))
    });
    add!("findIsA", |_l, st, (i, class, deep) => (I, String, Option<bool>)| {
        Ok(walk(&st, i.0, deep.unwrap_or(false), |d, c| meta::is_a(&d.get(c).class, &class)))
    });
    add!("ancestor", |_l, st, (i, name) => (I, String)| Ok(ancestor(&st, i.0, |a| a.name == name)));
    add!("ancestorClass", |_l, st, (i, class) => (I, String)| Ok(ancestor(&st, i.0, |a| a.class == class)));
    add!("ancestorIsA", |_l, st, (i, class) => (I, String)| {
        Ok(ancestor(&st, i.0, |a| meta::is_a(&a.class, &class)))
    });
    add!("children", |lua, st, i => I| {
        let list = st.shared.borrow().dom.try_get(i.0).map(|i| i.children.clone()).unwrap_or_default();
        st.list(lua, list)
    });
    add!("descendants", |lua, st, i => I| {
        let list = st.shared.borrow().dom.descendants(i.0);
        st.list(lua, list)
    });
    add!("isA", |_l, st, (i, class) => (I, String)| Ok(meta::is_a(&st.class_of(i.0)?, &class)));
    add!("isDescendantOf", |_l, st, (i, a) => (I, Option<I>)| {
        let dom = &st.shared.borrow().dom;
        Ok(match a {
            Some(a) => dom.is_descendant(i.0, a.0),
            // In Roblox `IsDescendantOf(nil)` is true for instances outside the tree.
            None => !dom.is_descendant(i.0, dom.root()),
        })
    });
    add!("fullName", |_l, st, i => I| Ok(st.shared.borrow().dom.full_name(i.0)));
    add!("clone", |_l, st, i => I| {
        let count = 1 + st.shared.borrow().dom.descendants(i.0).len();
        st.count_new(count)?;
        Ok(st.clone_tree(i.0).map(I))
    });
    add!("destroy", |lua, st, i => I| st.destroy(lua, i.0));
    add!("clear", |lua, st, i => I| {
        let list = st.shared.borrow().dom.try_get(i.0).map(|i| i.children.clone()).unwrap_or_default();
        list.into_iter().try_for_each(|c| st.destroy(lua, c))
    });
    add!("isDestroyed", |_l, st, i => I| Ok(st.dying.borrow().contains(&i.0)));

    add!("setAttribute", |lua, st, (i, name, v) => (I, String, mlua::Value)| {
        if name.is_empty() || name.len() > 100 {
            return Err(fail("An attribute name must be 1 to 100 letters"));
        }
        let v = guess(&v, lua)
            .filter(|v| !matches!(v, Value::Ref(_)))
            .ok_or_else(|| fail(format!("An attribute cannot hold {}", type_name(&v))))?;
        {
            let dom = &mut st.shared.borrow_mut().dom;
            let Some(item) = dom.get_mut(i.0) else { return Ok(()) };
            if item.attributes.get(&name).unwrap_or(&Value::Nil) == &v {
                return Ok(());
            }
            if v == Value::Nil {
                item.attributes.remove(&name);
            } else {
                item.attributes.insert(name.clone(), v);
            }
        }
        st.fire(i.0, &format!("attr:{name}"), || Ok(MultiValue::new()))?;
        st.fire(i.0, "AttributeChanged", || name.as_str().into_lua_multi(lua))
    });
    add!("getAttribute", |lua, st, (i, name) => (I, String)| {
        let v = st.shared.borrow().dom.try_get(i.0).and_then(|i| i.attributes.get(&name).cloned());
        to_lua(lua, &v.unwrap_or(Value::Nil))
    });
    add!("getAttributes", |lua, st, i => I| {
        let all = st.shared.borrow().dom.try_get(i.0).map(|i| i.attributes.clone()).unwrap_or_default();
        let t = lua.create_table()?;
        for (k, v) in &all {
            t.set(k.as_str(), to_lua(lua, v)?)?;
        }
        Ok(t)
    });
    add!("propSignal", |lua, st, (i, name) => (I, String)| {
        let class = st.class_of(i.0)?;
        let name = match st.member(&class, &name)? {
            Some(Member::Prop(p, _)) => p.name,
            _ if matches!(name.as_str(), "Name" | "Parent") => name.as_str(),
            _ => return Err(st.unknown(i.0, &class, &name)),
        };
        sched::signal(lua, i.0, format!("prop:{name}"))
    });
    add!("getTags", |_l, st, i => I| Ok(st.tags(i.0)));
    add!("setTag", |lua, st, (i, tag, on) => (I, String, bool)| {
        let mut tags = st.tags(i.0);
        if tag.is_empty() || tag.contains('\n') || tags.contains(&tag) == on {
            return Ok(());
        }
        if on { tags.push(tag.clone()) } else { tags.retain(|t| *t != tag) }
        let inside = {
            let dom = &mut st.shared.borrow_mut().dom;
            dom.set(i.0, "Tags", Value::String(tags.join("\n")));
            dom.is_descendant(i.0, dom.root())
        };
        if inside { st.tell_tag(lua, i.0, &tag, on) } else { Ok(()) }
    });
    add!("tagged", |lua, st, tag => String| {
        let all = {
            let dom = &st.shared.borrow().dom;
            dom.descendants(dom.root())
        };
        st.list(lua, all.into_iter().filter(|i| st.tags(*i).contains(&tag)).collect::<Vec<_>>())
    });
    add!("service", |lua, st, name => String| {
        if !meta::is_service(&name) {
            return Err(fail(format!(
                "Unknown service '{name}'{}",
                meta::suggest(&name, meta::services())
            )));
        }
        let id = st.shared.borrow_mut().dom.service(&name);
        st.instance(lua, id)
    });
    add!("findService", |_l, st, name => String| Ok(st.find_service(&name).map(I)));
    // For properties outside the database, for example `_Emit`, which `sim` reads.
    add!("rawSet", |lua, st, (i, name, v) => (I, String, mlua::Value)| {
        let v = guess(&v, lua).ok_or_else(|| wrong(&v, "property value"))?;
        st.shared.borrow_mut().dom.set(i.0, &name, v);
        Ok(())
    });
    add!("rawGet", |lua, st, (i, name) => (I, String)| {
        let v = st.shared.borrow().dom.prop(i.0, &name).cloned().unwrap_or(Value::Nil);
        to_lua(lua, &v)
    });
    Ok(())
}
