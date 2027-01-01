//! Claim shovel item, hand checks and corner-click demarcation. MINEVATES PATCH: new file.
use mcsv_common as c;
use pumpkin_plugin_api::common::Hand;
use pumpkin_plugin_api::data_components::DataComponent;
use pumpkin_plugin_api::player::Player;
use pumpkin_plugin_api::ItemStack;

use crate::land;
use crate::lang::Lang;

use super::visual::clear_center_marks;
use super::{Answers, NS, PREFIX, State, free, key, lang_of, problem};

const TOOL_KEY: &str = "tool";

async fn name_of(stack: Option<ItemStack>) -> String {
    match stack {
        Some(s) if s.get_count().await > 0 => land::short(&s.get_registry_key().await).to_lowercase(),
        _ => String::new(),
    }
}

pub(super) async fn held(p: &Player) -> String {
    name_of(p.get_inventory_item(p.get_selected_slot())).await
}

/// MINEVATES PATCH: the item in the other hand. Pumpkin fires one `PlayerInteractEvent` per hand, and a rule that reads
/// only the main hand lets a bucket or a hoe in the off hand through.
pub(super) async fn held_off(p: &Player) -> String {
    name_of(p.get_inventory().get_item_in_hand(Hand::Left)).await
}

/// MINEVATES PATCH: dedicated unbreakable golden shovel for land claims.
pub(super) async fn claim_shovel(l: &Lang) -> ItemStack {
    let stack = ItemStack::new("minecraft:golden_shovel", 1);
    stack.set_custom_name(Some(c::color(&l.s("shovel-name")))).await;
    stack.set_lore(l.s("shovel-lore").lines().map(c::color).collect()).await;
    stack.set_component(DataComponent::Unbreakable, vec![]).await;
    stack.set_component(DataComponent::EnchantmentGlintOverride, vec![1]).await;
    stack.set_custom_data(NS.to_owned(), TOOL_KEY.to_owned(), c::game::string_tree("claim_shovel")).await;
    stack
}

pub(super) async fn is_exclusive_shovel(stack: &ItemStack) -> bool {
    stack.get_count().await > 0
        && land::short(&stack.get_registry_key().await).eq_ignore_ascii_case("golden_shovel")
        && stack.has_custom_data(NS.to_owned(), TOOL_KEY.to_owned()).await
}

/// The same for a slot that may be empty.
pub(super) async fn is_shovel(stack: Option<ItemStack>) -> bool {
    match stack {
        Some(stack) => is_exclusive_shovel(&stack).await,
        None => false,
    }
}

/// MINEVATES PATCH: the only item that marks corners and shows the lines. No option lets another one do it.
pub(super) async fn holding_exclusive_shovel(p: &Player) -> bool {
    is_shovel(p.get_inventory_item(p.get_selected_slot())).await
}

/// MINEVATES PATCH: block vanilla off-hand shovel actions as well.
pub(super) async fn offhand_exclusive_shovel(p: &Player) -> bool {
    is_shovel(p.get_inventory().get_item_in_hand(Hand::Left)).await
}

pub(super) async fn has_exclusive_shovel(p: &Player) -> bool {
    for slot in 0u8..36 {
        if is_shovel(p.get_inventory_item(slot)).await {
            return true;
        }
    }
    offhand_exclusive_shovel(p).await
}

/// MINEVATES PATCH: remove any exclusive claim shovel from inventory/offhand (used on death).
pub(super) async fn strip_exclusive_shovel(p: &Player) {
    for slot in 0u8..36 {
        if is_shovel(p.get_inventory_item(slot)).await {
            p.set_inventory_item(slot, None).await;
        }
    }
    let inv = p.get_inventory();
    if is_shovel(inv.get_off_hand()).await {
        inv.set_off_hand(None).await;
    }
}

/// The corners a click here would claim, or resize a claim to, if it would: the same conditions as in `tool_click`.
fn click_area(st: &State, k: &str, dim: &str, x: i32, z: i32) -> Option<((i32, i32), (i32, i32))> {
    let session = st.sessions.get(k)?;
    if let Some((id, fixed)) = session.resize {
        let cl = st.book.claims.iter().find(|cl| cl.id == id)?;
        return (cl.dim == dim && (cl.owner == k || st.ignoring.contains(k))).then_some((fixed, (x, z)));
    }
    let (first_dim, fx, fz) = session.first.as_ref()?;
    (first_dim == dim && (*fx, *fz) != (x, z)).then_some(((*fx, *fz), (x, z)))
}

/// A right click with the claim tool. It pins no line (`visual::show`): the shovel in the hand already shows them, and
/// they have to go away with it. Does nothing while `ans` still has something to ask: call it again then.
pub(super) fn tool_click(st: &mut State, ans: &mut Answers, p: &Player, x: i32, z: i32) {
    let l = &lang_of(Some(p));
    let k = key(p);
    let name = p.get_name();
    let dim = p.get_world().get_dimension();
    let allowed = match click_area(st, &k, &dim, x, z) {
        Some((a, b)) => match ans.area(&k, &dim, a, b) {
            Some(verdict) => verdict,
            None => return,
        },
        None => Ok(()),
    };
    let left = free(st, &k);
    let session = st.sessions.entry(k.clone()).or_default();
    let line = if let Some((id, fixed)) = session.resize.take() {
        // MINEVATES PATCH: verify claim still exists, is in the same world, and is still owned by the player.
        match st.book.claims.iter().find(|cl| cl.id == id) {
            None => {
                clear_center_marks(p, session);
                l.s("resize-gone")
            }
            Some(cl) if cl.dim != dim => {
                clear_center_marks(p, session);
                l.s("resize-world")
            }
            Some(cl) if cl.owner != k && !st.ignoring.contains(&k) => {
                clear_center_marks(p, session);
                l.s("resize-not-owner")
            }
            Some(_) => match allowed.and_then(|()| st.book.resize(&st.cfg, id, fixed, (x, z), left)) {
                Ok(()) => {
                    st.dirty = true;
                    l.t("resized", &[("left", &l.num(free(st, &k)))])
                }
                Err(e) => problem(l, &e),
            },
        }
    } else if session.first.as_ref().is_some_and(|(d, fx, fz)| d == &dim && *fx == x && *fz == z) {
        // MINEVATES PATCH: clicking the same first corner again cancels demarcation.
        session.first = None;
        clear_center_marks(p, session);
        l.s("cancelled")
    } else if let Some((first_dim, fx, fz)) = session.first.take().filter(|f| f.0 == dim) {
        debug_assert_eq!(first_dim, dim);
        match allowed.and_then(|()| st.book.create(&st.cfg, &k, &name, &dim, (fx, fz), (x, z), left, c::now_secs())) {
            Ok(id) => {
                st.dirty = true;
                st.ledgers.entry(k.clone()).or_default().name = name;
                // MINEVATES PATCH: the same lines as a claim made by command
                let size = st.book.claims.iter().find(|cl| cl.id == id).map_or((0, 0), |cl| (cl.x2 - cl.x1 + 1, cl.z2 - cl.z1 + 1));
                land::created_text(l, size.0, size.1, free(st, &k))
            }
            Err(e) => problem(l, &e),
        }
    } else {
        let here = st.book.at(&dim, x, z).cloned();
        match here {
            Some(cl) if (cl.owner == k || st.ignoring.contains(&k)) && cl.is_corner(x, z) => {
                let fixed = (if x == cl.x1 { cl.x2 } else { cl.x1 }, if z == cl.z1 { cl.z2 } else { cl.z1 });
                st.sessions.entry(k).or_default().resize = Some((cl.id, fixed));
                l.s("corner-move")
            }
            Some(cl) => {
                l.t("this-claim-of", &[("claim", &super::describe(l, &cl))])
            }
            None => {
                st.sessions.entry(k).or_default().first = Some((dim, x, z));
                l.t("corner-first", &[("x", &x), ("z", &z)])
            }
        }
    };
    super::debug(&format!("{} clicou com a pa em {x},{z}: {}", p.get_name(), c::plain(&land::unmark(&line)).replace('\n', " |")));
    // MINEVATES PATCH: through `rich`, so the button of a new claim can be clicked
    p.send_system_message(super::commands::rich(l, &format!("{PREFIX}{line}")), false);
}
