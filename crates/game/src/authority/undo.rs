//! Taking back a player's last change to their kit. An undo holds the kit
//! from before and after the action, and applies only while the kit still
//! matches "after": loot, gold, or a level-up in between makes it stale, so
//! undo never hands back more than the action took.

use super::*;
use crate::item::{Equipment, Pack};
use crate::stats::Attributes;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Kit {
    gear: Equipment,
    pack: Pack,
    base: Attributes,
    points: u16,
}

impl Kit {
    fn of(h: &Hero) -> Kit {
        Kit {
            gear: h.gear.clone(),
            pack: h.pack.clone(),
            base: h.base,
            points: h.points,
        }
    }

    fn matches(&self, h: &Hero) -> bool {
        self.gear == h.gear && self.pack == h.pack && self.base == h.base && self.points == h.points
    }
}

#[derive(Debug)]
pub(super) struct Undo {
    label: String,
    before: Kit,
    after: Kit,
    /// What a drink added, taken back with it.
    hp: u32,
    blood: u32,
}

/// What the undo button says, for the actions that can be undone.
fn label(action: Action, before: &Kit) -> Option<String> {
    let packed = |i: u8| before.pack.items.get(usize::from(i)).map(Item::name);
    Some(match action {
        Action::Equip(i) => format!("equip {}", packed(i)?),
        Action::Unequip(slot) => format!("take off {}", before.gear.get(slot)?.name()),
        Action::Discard(i) => format!("discard {}", packed(i)?),
        Action::Sell(i) => format!("sell {}", packed(i)?),
        Action::Buy(Ware::Potion(p)) => format!("buy {}", p.name()),
        Action::Buy(Ware::Item(b)) => format!("buy {}", b.name()),
        Action::Spend(attr) => format!("spend a point on {}", attr.name()),
        Action::Drink(p @ (Potion::Health | Potion::Blood)) => format!("drink {}", p.name()),
        _ => return None,
    })
}

impl Room {
    pub(super) fn kit(&self, id: ActorId) -> Option<Kit> {
        self.actors.get(&id)?.hero().map(Kit::of)
    }

    fn pools(&self, id: ActorId) -> (u32, u32) {
        self.actors.get(&id).map_or((0, 0), |a| (a.hp, a.blood))
    }

    /// Runs `action`, and remembers how to take it back if it can be.
    pub(super) fn act_and_remember(&mut self, id: ActorId, action: Action) {
        let before = self.kit(id);
        let (hp, blood) = self.pools(id);
        self.act(id, action);
        let (Some(before), Some(after)) = (before, self.kit(id)) else {
            return;
        };
        if before == after {
            return;
        }
        let Some(label) = label(action, &before) else {
            return;
        };
        let drank = matches!(action, Action::Drink(_));
        let (hp2, blood2) = self.pools(id);
        let undo = Undo {
            label,
            before,
            after,
            hp: if drank { hp2.saturating_sub(hp) } else { 0 },
            blood: if drank { blood2.saturating_sub(blood) } else { 0 },
        };
        if let Some(h) = self.humans.get_mut(&id) {
            h.undo = Some(undo);
        }
    }

    /// The undo button's label while an undo would apply.
    pub(super) fn undo_label(&self, id: ActorId) -> Option<String> {
        let u = self.humans.get(&id)?.undo.as_ref()?;
        let h = self.actors.get(&id)?.hero()?;
        u.after.matches(h).then(|| u.label.clone())
    }

    pub(super) fn undo(&mut self, id: ActorId) {
        let Some(u) = self.humans.get_mut(&id).and_then(|h| h.undo.take()) else {
            return self.note(id, "Nothing to undo.");
        };
        let Some(a) = self.actors.get_mut(&id) else { return };
        let current = a.hero().is_some_and(|h| u.after.matches(h));
        // A drink whose health already went to blows stays drunk.
        if !current || (u.hp > 0 && a.hp <= u.hp) || a.blood < u.blood {
            return self.note(id, "Too late to undo that.");
        }
        a.hp -= u.hp;
        a.blood -= u.blood;
        if let Some(h) = a.hero_mut() {
            let Kit {
                gear,
                pack,
                base,
                points,
            } = u.before;
            h.gear = gear;
            h.pack = pack;
            h.base = base;
            h.points = points;
            h.refresh();
        }
        self.clamp_pools(id);
        self.note(id, format!("Undid: {}.", u.label));
    }
}
