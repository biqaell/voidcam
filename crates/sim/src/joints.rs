//! The assembly tree: starting from the root part, the position of every connected part is computed
//! through its joint.

use crate::space::{
    Places, Scan, Warnings, is_part, local, part_place, rigid, shape, shape_size, size,
};
use panggung_core::glam::{Affine3A, Vec3};
use panggung_core::{Dom, Id};
use std::collections::{HashMap, HashSet, VecDeque};

/// The ends of a joint: `b = a * pre * Transform * post^-1`.
#[derive(Clone, Copy)]
pub struct Ends {
    pub a: Id,
    pub b: Id,
    pub pre: Affine3A,
    pub post: Affine3A,
}

pub fn ends(dom: &Dom, id: Id) -> Option<Ends> {
    let class = dom.try_get(id)?.class.as_str();
    let attached = |name| {
        let (part, place) = local(dom, dom.reference(id, name)?)?;
        Some((part?, place))
    };
    let e = match (class, attached("Attachment0"), attached("Attachment1")) {
        ("RigidConstraint" | "AnimationConstraint", Some((a, pre)), Some((b, post))) => {
            Ends { a, b, pre, post }
        }
        ("RigidConstraint", ..) => return None,
        _ => Ends {
            a: dom.reference(id, "Part0")?,
            b: dom.reference(id, "Part1")?,
            pre: dom.cframe(id, "C0"),
            post: dom.cframe(id, "C1"),
        },
    };
    let ok = e.a != e.b
        && [e.a, e.b].iter().all(|p| is_part(&dom.get(*p).class))
        && (e.pre.is_finite() && e.post.is_finite());
    ok.then_some(e)
}

/// A joint whose `Transform` may be moved by clips or IK.
pub fn is_motor(class: &str) -> bool {
    matches!(class, "Motor6D" | "AnimationConstraint")
}

#[derive(Clone, Copy)]
pub struct Edge {
    /// The joint instance; automatic accessory connections use the Accessory's id.
    pub id: Id,
    a: usize,
    b: usize,
    pub rel: Affine3A,
    pub motor: bool,
}

pub struct Link {
    pub parent: usize,
    pub edge: usize,
    /// The root is on side `b`, so the joint is traversed in reverse.
    pub reversed: bool,
}

/// A set of connected parts. `members[0]` is the root.
pub struct Assembly {
    pub members: Vec<usize>,
    pub anchored: bool,
    pub motor: bool,
}

pub struct Tree {
    pub parts: Vec<Id>,
    pub index: HashMap<Id, usize>,
    pub places: Vec<Affine3A>,
    pub links: Vec<Option<Link>>,
    pub edges: Vec<Edge>,
    pub assemblies: Vec<Assembly>,
}

/// Memory between frames.
#[derive(Default)]
pub struct Joints {
    /// The offset a WeldConstraint locked when it first became active.
    welds: HashMap<Id, (Id, Id, Affine3A, f32)>,
    /// The last `CFrame` `sim` wrote for a connected part.
    pub written: Places,
}

impl Joints {
    pub fn tree(&mut self, dom: &Dom, scan: &Scan, warn: &mut Warnings) -> Tree {
        let parts = scan.parts.clone();
        let index: HashMap<Id, usize> = parts.iter().enumerate().map(|(i, p)| (*p, i)).collect();
        let places: Vec<Affine3A> = parts.iter().map(|p| part_place(dom, *p)).collect();
        let mut edges = vec![];
        let mut welds = HashMap::new();
        for id in &scan.joints {
            if !dom.bool(*id, "Enabled", true) {
                continue;
            }
            let Some(e) = ends(dom, *id) else { continue };
            let (Some(a), Some(b)) = (index.get(&e.a), index.get(&e.b)) else {
                continue;
            };
            let class = dom.get(*id).class.as_str();
            let rel = if class == "WeldConstraint" {
                // `Model:ScaleTo` raises `_Lock` so that the offset is locked again at the new
                // size.
                let lock = dom.number(*id, "_Lock", 0.0);
                let old = self
                    .welds
                    .get(id)
                    .filter(|w| (w.0, w.1, w.3) == (e.a, e.b, lock));
                let rel = old.map_or_else(|| places[*a].inverse() * places[*b], |w| w.2);
                welds.insert(*id, (e.a, e.b, rel, lock));
                rel
            } else {
                relative(dom, *id, &e)
            };
            edges.push(Edge {
                id: *id,
                a: *a,
                b: *b,
                rel,
                motor: is_motor(class),
            });
        }
        self.welds = welds;
        accessories(dom, scan, &index, &mut edges);
        let mut tree = Tree {
            links: parts.iter().map(|_| None).collect(),
            parts,
            index,
            places,
            edges,
            assemblies: vec![],
        };
        tree.connect(dom, warn);
        tree.follow_moves(dom, &self.written);
        tree.solve();
        tree
    }

    /// Record the final result and return the parts whose `CFrame` needs to be written.
    pub fn finish(&mut self, dom: &Dom, tree: &Tree) -> Vec<(Id, Affine3A)> {
        let mut out = vec![];
        self.written.clear();
        for a in &tree.assemblies {
            for (n, m) in a.members.iter().enumerate() {
                let (id, place) = (tree.parts[*m], tree.places[*m]);
                let now = dom.cframe(id, "CFrame");
                // An anchored root belongs to the script: written only when a member dragged it
                // along.
                let kept = n == 0 && a.anchored && part_place(dom, id) == place;
                if !kept && now != place {
                    out.push((id, place));
                }
                self.written.insert(id, if kept { now } else { place });
            }
        }
        out
    }
}

/// The position of `b` relative to `a` according to its joint now.
fn relative(dom: &Dom, id: Id, e: &Ends) -> Affine3A {
    let transform = if is_motor(&dom.get(id).class) {
        dom.cframe(id, "Transform")
    } else {
        Affine3A::IDENTITY
    };
    let m = e.pre * transform * e.post.inverse();
    if m.is_finite() {
        rigid(crate::space::turn(&m), crate::space::at(&m))
    } else {
        Affine3A::IDENTITY
    }
}

/// Accessories from files often have no joint yet: Roblox attaches them through Attachments of the
/// same name.
fn accessories(dom: &Dom, scan: &Scan, index: &HashMap<Id, usize>, edges: &mut Vec<Edge>) {
    let joined: HashSet<usize> = edges.iter().flat_map(|e| [e.a, e.b]).collect();
    for acc in &scan.accessories {
        let handle = dom
            .find_child(*acc, "Handle")
            .and_then(|h| Some((h, *index.get(&h)?)));
        let (Some((handle, b)), Some(model)) = (handle, dom.get(*acc).parent) else {
            continue;
        };
        if joined.contains(&b)
            || dom.bool(handle, "Anchored", false)
            || dom.child_of_class(model, "Humanoid").is_none()
        {
            continue;
        }
        let own: Vec<Id> = dom
            .get(handle)
            .children
            .iter()
            .copied()
            .filter(|c| dom.get(*c).class == "Attachment")
            .collect();
        let limbs = || {
            dom.get(model)
                .children
                .iter()
                .copied()
                .filter(|p| index.contains_key(p))
        };
        let by_name = own.iter().find_map(|a| {
            let name = &dom.get(*a).name;
            limbs().find_map(|p| {
                let other = dom
                    .find_child(p, name)
                    .filter(|o| dom.get(*o).class == "Attachment")?;
                Some((
                    p,
                    dom.cframe(other, "CFrame") * dom.cframe(*a, "CFrame").inverse(),
                ))
            })
        });
        let on_head = || {
            let head = limbs().find(|p| dom.get(*p).name == "Head")?;
            let top = Affine3A::from_translation(Vec3::Y * 0.5);
            Some((head, top * dom.cframe(*acc, "AttachmentPoint").inverse()))
        };
        if let Some((limb, rel)) = by_name.or_else(on_head) {
            edges.push(Edge {
                id: *acc,
                a: index[&limb],
                b,
                rel,
                motor: false,
            });
        }
    }
}

impl Tree {
    fn connect(&mut self, dom: &Dom, warn: &mut Warnings) {
        let mut near: HashMap<usize, Vec<usize>> = HashMap::new();
        for (n, e) in self.edges.iter().enumerate() {
            near.entry(e.a).or_default().push(n);
            near.entry(e.b).or_default().push(n);
        }
        let anchored: Vec<bool> = self
            .parts
            .iter()
            .map(|p| dom.bool(*p, "Anchored", false))
            .collect();
        for e in &self.edges {
            if e.motor
                && anchored[e.a]
                && anchored[e.b]
                && dom.cframe(e.id, "Transform") != Affine3A::IDENTITY
            {
                warn.once(format!(
                    "{} does not move because both of its parts are Anchored. Anchoring only HumanoidRootPart is enough",
                    dom.full_name(e.id)
                ));
            }
        }
        // Anchors first, all at once, so that each part follows its nearest anchor.
        let mut owner: Vec<Option<usize>> = vec![None; self.parts.len()];
        let mut queue = VecDeque::new();
        for i in (0..self.parts.len()).filter(|i| anchored[*i]) {
            if near.contains_key(&i) {
                owner[i] = Some(self.assemblies.len());
                self.assemblies.push(Assembly {
                    members: vec![i],
                    anchored: true,
                    motor: false,
                });
                queue.push_back(i);
            }
        }
        self.spread(&near, &mut owner, queue);
        let primary: HashSet<Id> = self
            .parts
            .iter()
            .filter_map(|p| dom.get(*p).parent)
            .filter_map(|m| dom.reference(m, "PrimaryPart"))
            .collect();
        for first in 0..self.parts.len() {
            if anchored[first] || owner[first].is_some() {
                continue;
            }
            let mut group = vec![first];
            let mut seen = HashSet::from([first]);
            let mut n = 0;
            while n < group.len() {
                for e in near.get(&group[n]).into_iter().flatten() {
                    for next in [self.edges[*e].a, self.edges[*e].b] {
                        if seen.insert(next) {
                            group.push(next);
                        }
                    }
                }
                n += 1;
            }
            let score = |i: usize| {
                let id = self.parts[i];
                let named = u8::from(dom.get(id).name == "HumanoidRootPart") * 2
                    + u8::from(primary.contains(&id));
                let s = shape_size(shape(dom, id), size(dom, id));
                (named, dom.number(id, "RootPriority", 0.0), s.x * s.y * s.z)
            };
            let root = group
                .iter()
                .copied()
                .max_by(|x, y| {
                    let (a, b) = (score(*x), score(*y));
                    (a.0.cmp(&b.0))
                        .then(a.1.total_cmp(&b.1))
                        .then(a.2.total_cmp(&b.2))
                        .then(y.cmp(x))
                })
                .unwrap_or(first);
            owner[root] = Some(self.assemblies.len());
            self.assemblies.push(Assembly {
                members: vec![root],
                anchored: false,
                motor: false,
            });
            self.spread(&near, &mut owner, VecDeque::from([root]));
        }
    }

    fn spread(
        &mut self,
        near: &HashMap<usize, Vec<usize>>,
        owner: &mut [Option<usize>],
        mut queue: VecDeque<usize>,
    ) {
        while let Some(at) = queue.pop_front() {
            let Some(group) = owner[at] else { continue };
            for n in near.get(&at).into_iter().flatten() {
                let e = self.edges[*n];
                let (next, reversed) = if e.a == at { (e.b, false) } else { (e.a, true) };
                if owner[next].is_some() {
                    continue;
                }
                owner[next] = Some(group);
                self.links[next] = Some(Link {
                    parent: at,
                    edge: *n,
                    reversed,
                });
                self.assemblies[group].members.push(next);
                self.assemblies[group].motor |= e.motor;
                queue.push_back(next);
            }
        }
    }

    /// A script that sets the `CFrame` of one part moves its whole assembly, as in Roblox.
    fn follow_moves(&mut self, dom: &Dom, written: &Places) {
        for n in 0..self.assemblies.len() {
            let members = &self.assemblies[n].members;
            let root = members[0];
            let changed = |i: usize| {
                let id = self.parts[i];
                written
                    .get(&id)
                    .is_some_and(|w| *w != dom.cframe(id, "CFrame"))
            };
            if members.len() < 2 || !written.contains_key(&self.parts[root]) || changed(root) {
                continue;
            }
            if let Some(moved) = members[1..].iter().copied().find(|m| changed(*m)) {
                let m = self.places[moved] * self.offset_from_root(moved).inverse();
                self.places[root] = rigid(crate::space::turn(&m), crate::space::at(&m));
            }
        }
    }

    pub fn step_of(&self, link: &Link) -> Affine3A {
        let rel = self.edges[link.edge].rel;
        if link.reversed { rel.inverse() } else { rel }
    }

    fn offset_from_root(&self, part: usize) -> Affine3A {
        let mut rel = Affine3A::IDENTITY;
        let mut at = part;
        while let Some(link) = &self.links[at] {
            rel = self.step_of(link) * rel;
            at = link.parent;
        }
        rel
    }

    /// Recompute the positions of all parts from the root; `members` is already sorted parents
    /// first.
    pub fn solve(&mut self) {
        for n in 0..self.assemblies.len() {
            for k in 1..self.assemblies[n].members.len() {
                let m = self.assemblies[n].members[k];
                if let Some(link) = &self.links[m] {
                    let place = self.places[link.parent] * self.step_of(link);
                    self.places[m] = rigid(crate::space::turn(&place), crate::space::at(&place));
                }
            }
        }
    }

    /// After `Transform` changes (IK).
    pub fn refresh(&mut self, dom: &Dom) {
        for e in self.edges.iter_mut().filter(|e| e.motor) {
            if let Some(ends) = ends(dom, e.id) {
                e.rel = relative(dom, e.id, &ends);
            }
        }
        self.solve();
    }

    pub fn place(&self, dom: &Dom, id: Id) -> Option<Affine3A> {
        let (part, place) = local(dom, id)?;
        Some(match part {
            Some(p) => {
                self.index
                    .get(&p)
                    .map_or_else(|| part_place(dom, p), |i| self.places[*i])
                    * place
            }
            None => place,
        })
    }
}
