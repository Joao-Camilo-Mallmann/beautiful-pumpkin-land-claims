//! Protection event handlers for Claims. MINEVATES PATCH: split out of `plugin.rs`.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use mcsv_common as c;
use pumpkin_plugin_api::block_entity::BlockEntityType;
use pumpkin_plugin_api::common::{BlockPos, ClickType, Hand};
use pumpkin_plugin_api::events::{
    BlockBreakEvent, BlockBurnEvent, BlockExplodeEvent, BlockFromToEvent, BlockPistonExtendEvent, BlockPistonRetractEvent, BlockPlaceEvent,
    BlockSpreadEvent, CreatureSpawnEvent, EntityDamageByEntityEvent, EntityExplodeEvent, EventHandler, EventPriority, EventRef,
    CrafterCraftEvent, FurnaceSmeltEvent,
    InventoryClickEvent, InventoryCloseEvent, PlayerBucketEmptyEvent, PlayerBucketFillEvent, PlayerChangedWorldEvent, PlayerCommandPreprocessEvent, PlayerDeathEvent,
    PlayerDropItemEvent, PlayerInteractEntityEvent, PlayerInteractEvent, PlayerLeaveEvent, PlayerRespawnEvent, ProjectileLaunchEvent,
    SignChangeEvent,
};
use pumpkin_plugin_api::player::Player;
use pumpkin_plugin_api::scheduler::schedule_delayed_task;
use pumpkin_plugin_api::screens_wit::Screen;
use pumpkin_plugin_api::wit::pumpkin::plugin::event::{EntityInteractionAction, InteractAction};
use pumpkin_plugin_api::world::{BlockFlags, World};
use pumpkin_plugin_api::{Context, EntityType, GameRule, GameRuleValue, Server};

use crate::land;

use super::tool::{
    has_exclusive_shovel, held, held_off, holding_exclusive_shovel, is_exclusive_shovel, is_shovel, offhand_exclusive_shovel, strip_exclusive_shovel, tool_click,
};
use super::visual::{clear_center_marks, reset_center_at, touch_border};
use super::{Answers, ClanFor, NS, PREFIX, State, debug, describe, key, now_ms, refresh_clans, same_clan, tr, try_lock};

fn deny(p: &Player, th: bool, owner: &str) {
    c::action_bar(p, &format!("&c{} {owner}", tr(th, "ที่นี่เป็นที่ดินของ", "Este Terreno pertence a")));
}

/// MINEVATES PATCH: a border on display is only drawn for its viewer, and the block behind it must not break.
/// The glass comes back by itself after the server answers the click with the real block.
fn border_blocks_dig(p: &Player, pos: (i32, i32, i32)) -> bool {
    if !touch_border(p, pos) {
        return false;
    }
    if let Some(st) = try_lock().as_mut().and_then(|g| g.as_mut()) {
        st.sessions.entry(key(p)).or_default().last_deny_at = c::now_secs();
    }
    c::action_bar(p, "&eA linha do terreno nao quebra enquanto esta aparecendo");
    debug(&format!("{}: quebra bloqueada na linha do terreno em {},{},{}", p.get_name(), pos.0, pos.1, pos.2));
    true
}

fn level_name(level: u8) -> &'static str {
    match level {
        0 => "nada",
        land::ACCESS => "acesso",
        land::CONTAINER => "bau",
        land::BUILD => "construir",
        _ => "dono",
    }
}

/// May this player do something needing `need` at this column? Says why not.
async fn may(p: &Player, x: i32, z: i32, need: u8) -> bool {
    // The answer of the Clans plugin first, when it decides: `decide` works on what is known then
    let asked = clans_that_decide(p, x, z, need);
    if !asked.is_empty() {
        refresh_clans(&asked, ClanFor::Build).await;
    }
    decide(p, x, z, need)
}

/// The two players whose clans decide here: only on a claim that trusts the clan of its owner, for somebody without a
/// permission of their own.
fn clans_that_decide(p: &Player, x: i32, z: i32, need: u8) -> Vec<String> {
    let guard = try_lock();
    let Some(st) = guard.as_ref().and_then(|g| g.as_ref()) else { return Vec::new() };
    let k = key(p);
    match st.book.at(&p.get_world().get_dimension(), x, z) {
        Some(cl) if !st.ignoring.contains(&k) && cl.level_of(&k, &p.get_name().to_lowercase()) < need && cl.trust.get(land::CLAN).copied().unwrap_or(0) >= need => {
            vec![k, cl.owner.clone()]
        }
        _ => Vec::new(),
    }
}

fn decide(p: &Player, x: i32, z: i32, need: u8) -> bool {
    // MINEVATES PATCH: fail closed if the state lock is busy.
    let Some(mut guard) = try_lock() else {
        debug(&format!("{} BLOQUEADO em {x},{z}: estado do plugin ocupado", p.get_name()));
        return false;
    };
    let Some(st) = guard.as_mut() else { return true };
    let dim = p.get_world().get_dimension();
    let k = key(p);
    let name = p.get_name();
    if st.ignoring.contains(&k) {
        debug(&format!("liberado {name} em {x},{z} (admin ignorando terrenos)"));
        return true;
    }
    let lower = name.to_lowercase();
    // MINEVATES PATCH: a peaceful clan's land and the band around it (issue #103)
    let pacifico = st.book.pacifico_em(&st.pacificos, &dim, x, z, st.cfg.pacifico_faixa).map(|(pc, cl)| (pc.tag.clone(), pc.membros.contains(&k) || cl.level_of(&k, &lower) >= need));
    let Some(cl) = st.book.at(&dim, x, z) else {
        return match pacifico {
            Some((tag, false)) => {
                negar_pacifico(st, p, &tag, &dim, x, z);
                false
            }
            _ => true,
        };
    };
    let level = cl.level_of(&k, &lower);
    let about = format!("{name} em {x},{z}: terreno #{} de {}, precisa de {}, tem {}", cl.id, cl.owner_name, level_name(need), level_name(level));
    if level >= need || pacifico.as_ref().is_some_and(|(_, ok)| *ok) {
        debug(&format!("liberado {about}{}", if level >= need { "" } else { " (pelo clan pacifico)" }));
        return true;
    }
    let (owner, owner_name, clan_level) = (cl.owner.clone(), cl.owner_name.clone(), cl.trust.get(land::CLAN).copied().unwrap_or(0));
    if clan_level >= need && same_clan(st, &k, &owner) {
        debug(&format!("liberado {about} (pelo cla)"));
        return true;
    }
    if let Some((tag, _)) = pacifico {
        negar_pacifico(st, p, &tag, &dim, x, z);
        return false;
    }
    debug(&format!("BLOQUEADO {about}"));
    let th = st.cfg.thai();
    st.sessions.entry(k).or_default().last_deny_at = c::now_secs();
    deny(p, th, &owner_name);
    false
}

/// MINEVATES PATCH: says no on a peaceful clan's land and keeps an alert for the staff.
fn negar_pacifico(st: &mut State, p: &Player, tag: &str, dim: &str, x: i32, z: i32) {
    c::action_bar(p, &format!("&a☮ Territorio pacifico do [{tag}]: &cgriefing aqui e punido"));
    let k = key(p);
    let now = c::now_secs();
    st.sessions.entry(k.clone()).or_default().last_deny_at = now;
    debug(&format!("BLOQUEADO {} em {x},{z}: territorio do clan pacifico [{tag}]", p.get_name()));
    if st.alertado.get(&k).is_some_and(|at| now < at + 30) {
        return;
    }
    st.alertado.insert(k.clone(), now);
    let mundo = dim.trim_start_matches("minecraft:");
    st.alertas.push((k, format!("{} tentou mexer no territorio pacifico do [{tag}] ({mundo} {x} {z})", p.get_name())));
}

/// MINEVATES PATCH: which clans are peaceful (issue #103). `None` = no answer: what was known stays.
pub(super) async fn ask_pacificos() -> Option<Vec<land::Pacifico>> {
    let answer = c::ipc("clans", &serde_json::json!({ "kind": "pacificos" })).await?;
    let list = serde_json::from_value::<Vec<serde_json::Value>>(answer.get("clans")?.clone()).ok()?;
    Some(
        list.iter()
            .map(|c| land::Pacifico {
                tag: c.get("tag").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned(),
                membros: c.get("membros").and_then(serde_json::Value::as_array).map(|m| m.iter().filter_map(|k| k.as_str().map(str::to_owned)).collect()).unwrap_or_default(),
            })
            .collect(),
    )
}

/// MINEVATES PATCH: somebody tried to break something on peaceful land: tell the staff online (issue #103).
pub(super) async fn send_alerts(players: &[Player], alerts: Vec<String>) {
    if alerts.is_empty() {
        return;
    }
    let mut staff = Vec::new();
    for p in players {
        if p.has_permission(format!("{NS}:admin")).await {
            staff.push(p);
        }
    }
    for texto in alerts {
        for p in &staff {
            c::tell(p, &format!("{PREFIX}&c[Alerta] &f{texto}"));
        }
        let _ = c::ipc("eventos", &serde_json::json!({ "kind": "discord", "admin": true, "texto": format!("🚨 {texto}") })).await;
    }
}

/// MINEVATES PATCH: once a second: the warning on entering the land of a peaceful clan (issue #103).
pub(super) fn pacificos_tick(st: &mut State, players: &[Player]) {
    let now = c::now_secs();
    for p in players {
        let k = key(p);
        let at = p.get_position();
        let aqui = st
            .book
            .pacifico_em(&st.pacificos, &p.get_world().get_dimension(), at.0.floor() as i32, at.2.floor() as i32, st.cfg.pacifico_faixa)
            .filter(|(pc, _)| !pc.membros.contains(&k))
            .map(|(pc, _)| pc.tag.clone());
        if st.vistos.get(&k) != Some(&aqui) {
            if let Some(tag) = &aqui {
                c::tell(p, &format!("{PREFIX}&a☮ Voce entrou no territorio pacifico do clan [{tag}]. &7Este clan nao compete: griefing aqui e punido."));
                c::action_bar(p, &format!("&a☮ Territorio pacifico do [{tag}]"));
                st.sessions.entry(k.clone()).or_default().last_deny_at = now;
            }
            st.vistos.insert(k, aqui);
        }
    }
}

/// A handler that may refuse what happened: `$judge` answers `true` to refuse. It has to be registered as blocking, or
/// Pumpkin does not take the refusal.
macro_rules! refuses {
    ($handler:ident, $event:ty, $judge:path) => {
        struct $handler;
        impl EventHandler<$event> for $handler {
            async fn handle(&self, server: Server, event: EventRef<'_, $event>) {
                let Ok(e) = event.get() else {
                    c::log_info(concat!(stringify!($event), " could not be read: nothing was protected"));
                    return;
                };
                if $judge(&server, &e).await && event.update(|e| e.cancelled = true).is_err() {
                    c::log_info(concat!(stringify!($event), " could not be refused"));
                }
            }
        }
    };
}

/// Building at one column: refused where the player may not.
async fn build_refused(p: &Player, x: i32, z: i32) -> bool {
    if !may(p, x, z, land::BUILD).await {
        return true;
    }
    // MINEVATES PATCH: a line drawn on this column follows the new ground
    super::visual::ground_touched(p, x, z);
    false
}

macro_rules! needs_build {
    ($handler:ident, $judge:ident, $event:ty, $player:expr, $pos:expr) => {
        async fn $judge(_server: &Server, e: &$event) -> bool {
            let player: fn(&$event) -> Option<&Player> = $player;
            let pos: fn(&$event) -> (i32, i32) = $pos;
            let (x, z) = pos(e);
            match player(e) {
                Some(p) => build_refused(p, x, z).await,
                None => false,
            }
        }
        refuses!($handler, $event, $judge);
    };
}

refuses!(OnBreak, BlockBreakEvent, on_break);
async fn on_break(_server: &Server, e: &BlockBreakEvent) -> bool {
    // MINEVATES PATCH: the dedicated claim shovel never breaks blocks, and breaking an optional fake center marker resyncs it.
    let Some(p) = e.player.as_ref() else { return false };
    let pos = (e.block_pos.x, e.block_pos.y, e.block_pos.z);
    if border_blocks_dig(p, pos) {
        return true;
    }
    reset_center_at(p, pos);
    if holding_exclusive_shovel(p).await {
        c::action_bar(p, "&7A Pa de Terreno nao quebra blocos");
        debug(&format!("{}: quebra bloqueada, esta com a Pa de Terreno", p.get_name()));
        return true;
    }
    build_refused(p, pos.0, pos.2).await
}

needs_build!(OnPlace, on_place, BlockPlaceEvent, |e| Some(&e.player), |e| (e.block_pos.x, e.block_pos.z));
needs_build!(OnBucketEmpty, on_bucket_empty, PlayerBucketEmptyEvent, |e| Some(&e.player), |e| (e.block_pos.x, e.block_pos.z));
needs_build!(OnBucketFill, on_bucket_fill, PlayerBucketFillEvent, |e| Some(&e.player), |e| (e.block_pos.x, e.block_pos.z));
needs_build!(OnSign, on_sign, SignChangeEvent, |e| Some(&e.player), |e| (e.block_pos.x, e.block_pos.z));
needs_build!(OnSpawnEgg, on_spawn_egg, CreatureSpawnEvent, |e| e.player.as_ref(), |e| (e.position.0.floor() as i32, e.position.2.floor() as i32));

/// MINEVATES PATCH: put the block back if the claim shovel in the off hand made a path or put out a campfire. The world
/// is the one of the click: two ticks later the player can be in another one, or gone.
fn undo_offhand_shovel(p: &Player, (x, y, z): (i32, i32, i32)) {
    let world = p.get_world();
    let dim = world.get_dimension();
    let before = world.get_block_state_id(BlockPos { x, y, z });
    schedule_delayed_task(2, move |server| async move {
        let Some(world) = server.get_all_worlds().into_iter().find(|w| w.get_dimension() == dim) else { return };
        if world.get_block_state_id(BlockPos { x, y, z }) != before && land::shovel_result(&world.get_block(BlockPos { x, y, z }).name) {
            world.set_block_state(BlockPos { x, y, z }, before, BlockFlags::NOTIFY_LISTENERS).await;
        }
    });
}

/// MINEVATES PATCH: seconds between two reminders about the old shovel.
const HINT_SECS: u64 = 30;

/// MINEVATES PATCH: `claim-tool` used to mark corners, and players still click with it: say which shovel
/// does it now. The click itself goes on as usual.
fn hint_old_tool(p: &Player, item: &str) {
    let Some(mut guard) = try_lock() else { return };
    let Some(st) = guard.as_mut() else { return };
    if item != st.cfg.claim_tool {
        return;
    }
    let now = c::now_secs();
    let session = st.sessions.entry(key(p)).or_default();
    if now < session.last_hint_at + HINT_SECS {
        return;
    }
    session.last_hint_at = now;
    c::action_bar(p, "&eEsta pa nao marca mais terreno. Pegue a certa com &f/claim pa");
}

/// A click with the claim shovel, or with the stick that says whose land it is.
async fn click_with_tool(p: &Player, (x, y, z): (i32, i32, i32), shovel: bool) {
    {
        let Some(mut guard) = try_lock() else { return };
        let Some(st) = guard.as_mut() else { return };
        // Global 200 ms anti-spam cooldown (also absorbs double-hand click packets)
        let now = now_ms();
        let session = st.sessions.entry(key(p)).or_default();
        if now.saturating_sub(session.last_click_ms) < 200 {
            return;
        }
        session.last_click_ms = now;
        session.last_click = Some(((x, y, z), now));
        if !shovel {
            let th = st.cfg.thai();
            match st.book.at(&p.get_world().get_dimension(), x, z) {
                // MINEVATES PATCH: only says whose it is. The lines are for who holds the claim shovel
                Some(cl) => c::tell(p, &format!("{PREFIX}&e{} {}", tr(th, "ที่ดินของ", "Terreno de"), describe(th, cl))),
                None => c::tell(p, &format!("{PREFIX}&7{}", tr(th, "ตรงนี้ยังไม่มีใครจอง", "Ninguem criou Terreno aqui"))),
            }
            return;
        }
    }
    let mut ans = Answers::default();
    // Again when the regions plugin had to be asked
    for _ in 0..3 {
        if let Some(st) = try_lock().as_mut().and_then(|g| g.as_mut()) {
            tool_click(st, &mut ans, p, x, z);
        }
        if !ans.fetch().await {
            return;
        }
    }
}

refuses!(OnInteract, PlayerInteractEvent, on_interact);
async fn on_interact(_server: &Server, e: &PlayerInteractEvent) -> bool {
    // MINEVATES PATCH: block vanilla shovel actions without breaking mining/eating when held in offhand.
    let p = &e.player;
    let mut on_border = false;
    if let Some(at) = &e.clicked_pos {
        let pos = (at.x, at.y, at.z);
        if matches!(e.action, InteractAction::LeftClickBlock) {
            if border_blocks_dig(p, pos) {
                return true;
            }
        } else {
            on_border = touch_border(p, pos);
        }
    }
    let main_ex = holding_exclusive_shovel(p).await;
    let off_ex = offhand_exclusive_shovel(p).await;
    if main_ex && !matches!(e.action, InteractAction::RightClickBlock) {
        return true;
    }
    let (InteractAction::RightClickBlock, Some(at)) = (&e.action, &e.clicked_pos) else { return false };
    let (x, y, z) = (at.x, at.y, at.z);
    let item = held(p).await;
    let Some(stick) = try_lock().as_ref().and_then(|g| g.as_ref()).map(|st| item == st.cfg.inspect_tool) else {
        return main_ex || (off_ex && land::shovel_changes(&e.block));
    };
    if main_ex || stick {
        if !main_ex || p.has_permission(format!("{NS}:claim")).await {
            click_with_tool(p, (x, y, z), main_ex).await;
        }
        return true;
    }
    // MINEVATES PATCH: the claim shovel does nothing in the off hand, and the rule is the same whichever hand
    // clicked. On a block a shovel changes, the click is refused with an empty main hand or where the player
    // may not build. With anything else in the main hand it has to go on (it may be placing a block), so what
    // the shovel did is undone right after.
    if off_ex && land::shovel_changes(&e.block) {
        if item.is_empty() || !may(p, x, z, land::BUILD).await {
            return true;
        }
        if !land::changes_like_a_shovel(&item) {
            undo_offhand_shovel(p, (x, y, z));
        }
    }
    // A border block comes back by itself (`touch_border`); this would hide it for 5 s
    if !on_border {
        reset_center_at(p, (x, y, z));
    }
    // MINEVATES PATCH: what the off hand holds counts like the main hand
    let off = if off_ex { String::new() } else { held_off(p).await };
    if land::is_bucket(&item) || land::is_bucket(&off) {
        // The fluid lands beside the clicked block: nobody pours across a border
        for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            if !may(p, x + dx, z + dz, land::BUILD).await {
                return true;
            }
        }
        return false;
    }
    // MINEVATES PATCH: a tool that does nothing to this chest or door does not ask for more than opening it
    let changes = [&item, &off].into_iter().any(|i| land::item_changes_world(i) && !land::tool_does_nothing(i, &e.block));
    let need = land::block_needs(&e.block).max(if changes { land::BUILD } else { 0 });
    if need > 0 && !may(p, x, z, need).await {
        return true;
    }
    if land::block_needs(&e.block) == 0 {
        hint_old_tool(p, &item);
    }
    false
}

/// MINEVATES PATCH: only the claims of the explosion's world count.
fn blast_blocked(world: &World, x: i32, z: i32) -> bool {
    let dim = world.get_dimension();
    let dim = Some(dim.as_str());
    // MINEVATES PATCH: a peaceful clan's band too (issue #103)
    let blocked = try_lock().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| {
        st.cfg.protect_explosions && st.book.in_dim(dim).any(|cl| !cl.explosions && cl.distance(x, z) <= 6)
            || st.book.in_dim(dim).any(|cl| st.pacificos.iter().any(|p| p.membros.contains(&cl.owner)) && cl.distance(x, z) <= st.cfg.pacifico_faixa + 6)
    });
    if blocked {
        debug(&format!("explosao bloqueada perto de terreno em {x},{z}"));
    }
    blocked
}

refuses!(OnEntityExplode, EntityExplodeEvent, on_entity_explode);
async fn on_entity_explode(_server: &Server, e: &EntityExplodeEvent) -> bool {
    blast_blocked(&e.target_world, e.position.0.floor() as i32, e.position.2.floor() as i32)
}

refuses!(OnBlockExplode, BlockExplodeEvent, on_block_explode);
async fn on_block_explode(_server: &Server, e: &BlockExplodeEvent) -> bool {
    blast_blocked(&e.target_world, e.block_pos.x, e.block_pos.z)
}

refuses!(OnFlow, BlockFromToEvent, on_flow);
/// Water and lava may not run from outside a claim into it.
async fn on_flow(_server: &Server, e: &BlockFromToEvent) -> bool {
    let to = e.to_pos;
    let claim = try_lock().as_ref().and_then(|g| g.as_ref()).and_then(|st| {
        (st.cfg.protect_fluids && !st.book.claims.is_empty()).then(|| st.book.at(&e.target_world.get_dimension(), to.x, to.z).cloned()).flatten()
    });
    let Some(claim) = claim else { return false };
    let fluid = |pos: BlockPos| {
        let state = pumpkin_plugin_api::world::block_state_to_info(e.target_world.get_block_state_id(pos))?;
        land::fluid_in(&state.name, state.properties.iter().any(|(k, v)| k == "waterlogged" && v == "true"))
    };
    // Pumpkin 0.3.1 says the place the fluid runs to twice, and not where it comes from: it is looked for around it
    let from = e.from_pos;
    let refused = if (from.x, from.y, from.z) == (to.x, to.y, to.z) {
        land::flows_in(|x, z| claim.covers(x, z), |x, y, z| fluid(BlockPos { x, y, z }), (to.x, to.y, to.z))
    } else {
        !claim.covers(from.x, from.z) && fluid(from).is_some()
    };
    if refused {
        debug(&format!("liquido bloqueado na borda: {},{}", to.x, to.z));
    }
    refused
}

/// A piston outside every claim but right beside one could push blocks into it. MINEVATES PATCH: only the claims of
/// the piston's world count.
fn piston_blocked(world: &World, x: i32, z: i32) -> bool {
    let dim = world.get_dimension();
    let blocked = try_lock().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| st.cfg.protect_pistons && st.book.piston_risk(Some(&dim), x, z));
    if blocked {
        debug(&format!("pistao bloqueado perto de terreno em {x},{z}"));
    }
    blocked
}

refuses!(OnPistonOut, BlockPistonExtendEvent, on_piston_out);
async fn on_piston_out(_server: &Server, e: &BlockPistonExtendEvent) -> bool {
    piston_blocked(&e.target_world, e.block_pos.x, e.block_pos.z)
}

refuses!(OnPistonIn, BlockPistonRetractEvent, on_piston_in);
async fn on_piston_in(_server: &Server, e: &BlockPistonRetractEvent) -> bool {
    piston_blocked(&e.target_world, e.block_pos.x, e.block_pos.z)
}

refuses!(OnBurn, BlockBurnEvent, on_burn);
async fn on_burn(_server: &Server, e: &BlockBurnEvent) -> bool {
    let guard = try_lock();
    let Some(st) = guard.as_ref().and_then(|g| g.as_ref()) else { return false };
    let on_claim = st.cfg.protect_fire && !st.book.claims.is_empty() && st.book.at(&e.target_world.get_dimension(), e.block_pos.x, e.block_pos.z).is_some();
    if on_claim {
        debug(&format!("fogo impedido de queimar em {},{}", e.block_pos.x, e.block_pos.z));
    }
    on_claim
}

refuses!(OnSpread, BlockSpreadEvent, on_spread);
/// Fire may not spread from outside a claim into it.
async fn on_spread(_server: &Server, e: &BlockSpreadEvent) -> bool {
    let guard = try_lock();
    let Some(st) = guard.as_ref().and_then(|g| g.as_ref()) else { return false };
    if !st.cfg.protect_fire || st.book.claims.is_empty() {
        return false;
    }
    let dim = e.target_world.get_dimension();
    let target = st.book.at_id(&dim, e.target_pos.x, e.target_pos.z);
    if target.is_none() || target == st.book.at_id(&dim, e.source_pos.x, e.source_pos.z) {
        return false;
    }
    // What is about to be there, and not what it comes from: a fire that burned its own support is gone by now, and spreads
    let fire = pumpkin_plugin_api::world::get_block_from_state_id(e.new_state_id).is_some_and(|b| b.name.contains("fire"));
    if fire {
        debug(&format!("fogo impedido de entrar no terreno em {},{}", e.target_pos.x, e.target_pos.z));
    }
    fire
}

/// The entity with this id near a player: its kind and block column. Entities carry no world or
/// position in their events, so we look around the player who touched them.
fn nearby(p: &Player, id: i32, reach: f64) -> Option<(String, i32, i32)> {
    p.as_entity().get_nearby_entities(reach, reach, reach).into_iter().find(|e| e.get_id() as i32 == id).map(|e| {
        let pos = e.get_position();
        (land::snake(&format!("{:?}", e.get_type())), pos.0.floor() as i32, pos.2.floor() as i32)
    })
}

refuses!(OnHit, EntityDamageByEntityEvent, on_hit);
/// Hitting animals, decorations and other players on claimed land.
async fn on_hit(server: &Server, e: &EntityDamageByEntityEvent) -> bool {
    let players = server.get_all_players();
    // MINEVATES PATCH: the dedicated claim shovel never deals damage.
    // MINEVATES PATCH: looked up once; an arrow is not a player, and only then is its shooter looked up
    let direct = players.iter().find(|p| p.as_entity().get_id() as i32 == e.damager_id);
    if let Some(attacker) = direct {
        if holding_exclusive_shovel(attacker).await {
            c::action_bar(attacker, "&7A Pa de Terreno nao causa dano");
            debug(&format!("{}: dano bloqueado, esta com a Pa de Terreno", attacker.get_name()));
            return true;
        }
    }
    let (entities, pvp, any) = match try_lock().as_ref().and_then(|g| g.as_ref()) {
        Some(st) => (st.cfg.protect_entities, st.cfg.claim_pvp, !st.book.claims.is_empty()),
        None => return false,
    };
    if !any || (!entities && pvp) {
        return false;
    }
    // A player's own hit, or an arrow whose shooter we saw; a mob's hit is not ours to judge
    let shot_by = try_lock().as_ref().and_then(|g| g.as_ref()).and_then(|st| st.arrows.get(&e.damager_id).map(|(shooter, _)| *shooter));
    let attacker = match shot_by {
        Some(shooter) => players.iter().find(|p| p.as_entity().get_id() as i32 == shooter),
        None => direct,
    };
    let Some(attacker) = attacker else { return false };
    if let Some(victim) = players.iter().find(|p| p.as_entity().get_id() as i32 == e.entity_id) {
        if pvp {
            return false;
        }
        let (pos, dim) = (victim.get_position(), victim.get_world().get_dimension());
        let on_claim = try_lock().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| st.book.at(&dim, pos.0.floor() as i32, pos.2.floor() as i32).is_some());
        if on_claim {
            debug(&format!("PVP bloqueado em terreno: {} contra {}", attacker.get_name(), victim.get_name()));
            let th = try_lock().as_ref().and_then(|g| g.as_ref()).is_none_or(|st| st.cfg.thai());
            c::action_bar(attacker, tr(th, "&cในที่ดินที่มีเจ้าของ ผู้เล่นทำร้ายกันไม่ได้", "&cProibido lutar em Terreno com dono"));
        }
        return on_claim;
    }
    if !entities {
        return false;
    }
    // An arrow reaches much further than a hand
    if let Some((kind, x, z)) = nearby(attacker, e.entity_id, if shot_by.is_some() { 96.0 } else { 8.0 }) {
        let need = land::entity_needs(&kind);
        return need > 0 && !may(attacker, x, z, need).await;
    }
    false
}

/// Remember who shot an arrow, so its hit can be judged like the shooter's own.
struct OnLaunch;
impl EventHandler<ProjectileLaunchEvent> for OnLaunch {
    async fn handle(&self, _server: Server, event: EventRef<'_, ProjectileLaunchEvent>) {
        let Ok(e) = event.get() else { return };
        if let (Some(shooter), Some(st)) = (e.shooter_id, try_lock().as_mut().and_then(|g| g.as_mut())) {
            let now = c::now_secs();
            if st.arrows.len() >= 4096 {
                st.arrows.retain(|_, (_, until)| *until > now);
                if st.arrows.len() >= 4096 {
                    if let Some((&oldest_id, _)) = st.arrows.iter().min_by_key(|(_, (_, until))| *until) {
                        st.arrows.remove(&oldest_id);
                    }
                }
            }
            st.arrows.insert(e.entity_id, (shooter, now + 60));
        }
    }
}

refuses!(OnUseEntity, PlayerInteractEntityEvent, on_use_entity);
/// Right-clicking animals, boats, item frames and armor stands on claimed land.
async fn on_use_entity(_server: &Server, e: &PlayerInteractEntityEvent) -> bool {
    // MINEVATES PATCH: the dedicated claim shovel has no entity interaction.
    if holding_exclusive_shovel(&e.player).await {
        return true;
    }
    // With the main hand empty the game uses the other one: the shovel would hang in the frame
    if held(&e.player).await.is_empty()
        && offhand_exclusive_shovel(&e.player).await
        && nearby(&e.player, e.entity_id, 8.0).is_some_and(|(kind, ..)| land::takes_items(&kind))
    {
        return true;
    }
    let on = try_lock().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| st.cfg.protect_entities && !st.book.claims.is_empty());
    if !on {
        return false;
    }
    if let Some((kind, x, z)) = nearby(&e.player, e.entity_id, 8.0) {
        let need = land::entity_needs(&kind);
        return need > 0 && !may(&e.player, x, z, need).await;
    }
    false
}

refuses!(OnFeed, PlayerInteractEntityEvent, on_feed);
/// MINEVATES PATCH: no feeding for breeding when the pen around the animal is full; the player
/// is told why. Checked on feeding, not on `EntityBreedEvent`: any plugin listening to that event
/// makes Pumpkin tick all entities one after another (`plugins_observe_entity_ticks`).
async fn on_feed(_server: &Server, e: &PlayerInteractEntityEvent) -> bool {
    if matches!(e.action, EntityInteractionAction::Attack) {
        return false;
    }
    let Some(cfg) = try_lock().as_ref().and_then(|g| g.as_ref()).map(|st| st.cfg.clone()) else { return false };
    if !cfg.breed_limit {
        return false;
    }
    let Some(hand) = e.player.get_inventory().get_item_in_hand(Hand::Right) else { return false };
    let Some(animal) = e.player.as_entity().get_nearby_entities(8.0, 8.0, 8.0).into_iter().find(|x| x.get_id() as i32 == e.entity_id) else {
        return false;
    };
    let kind = land::snake(&format!("{:?}", animal.get_type()));
    if !land::breeding_food(&kind, &hand.get_registry_key().await) {
        return false;
    }
    let r = cfg.breed_radius;
    let (mut same, mut total) = (0, 0);
    for other in animal.get_nearby_entities(r, r, r) {
        let k = land::snake(&format!("{:?}", other.get_type()));
        if land::is_animal(&k) {
            total += 1;
            same += u32::from(k == kind);
        }
    }
    if let Some(why) = land::breed_blocked(&cfg, &kind, same, total) {
        // One packet per right click (26.1+ Java sends only interact-at; Bedrock one action)
        c::tell(&e.player, &why);
        return true;
    }
    false
}

/// MINEVATES PATCH: the claim shovel is disposable: thrown away, it is gone and never lies on the ground.
fn shovel_gone(p: &Player) {
    debug(&format!("{}: Pa de Terreno jogada fora, apagada", p.get_name()));
    c::action_bar(p, "&eA Pa de Terreno sumiu. Para pegar outra: &f/claim pa");
}

refuses!(OnDrop, PlayerDropItemEvent, on_drop);
/// MINEVATES PATCH: the Q key with the claim shovel in the hand.
async fn on_drop(_server: &Server, e: &PlayerDropItemEvent) -> bool {
    // This item leaves the same hand as a shovel thrown right before
    forget_thrown(&e.player);
    if e.cancelled || !holding_exclusive_shovel(&e.player).await {
        return false;
    }
    e.player.set_inventory_item(e.player.get_selected_slot(), None).await;
    shovel_gone(&e.player);
    true
}

/// MINEVATES PATCH: a click outside the window with the claim shovel on the cursor: the player and the number of the click.
static THROWN: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
static CLICKS: AtomicU64 = AtomicU64::new(0);

/// Never held during a call to the server, which may come back into another handler.
fn thrown() -> MutexGuard<'static, Vec<(String, u64)>> {
    THROWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Nothing was thrown after all, or something else may have been: when in doubt the shovel stays on the ground.
fn forget_thrown(p: &Player) {
    if !thrown().is_empty() {
        let name = p.get_name();
        thrown().retain(|(who, _)| *who != name);
    }
}

/// MINEVATES PATCH: a plugin cannot empty the mouse cursor, so the shovel dragged out of the window does leave it. It is
/// taken away on the next tick, long before anyone can pick it up (40 ticks). An item says neither what it is nor who
/// threw it, but its flight says where it came from: only one that left this hand is removed, never the newest or the
/// nearest, which may be somebody else's. Not on `EntitySpawnEvent`: that costs 0.2 ms for every item of the server.
/// It depends on numbers of Pumpkin's item physics (`land::HAND_BELOW_EYE`, and the gravity and drag in
/// `land::thrown_from`). If they change in an update, no item matches and the shovel only stays on the ground:
/// `tests/bots/claims-pa-arrasto.sh` fails then, and the numbers have to be copied again.
fn remove_thrown_shovel(p: &Player) {
    let eye = p.as_entity().get_eye_position();
    let hand = (eye.0, eye.1 - land::HAND_BELOW_EYE, eye.2);
    let (name, dim) = (p.get_name(), p.get_world().get_dimension());
    let click = CLICKS.fetch_add(1, Ordering::Relaxed);
    thrown().push((name.clone(), click));
    schedule_delayed_task(1, move |server| async move {
        let waiting = thrown().len();
        thrown().retain(|(_, n)| *n != click);
        if thrown().len() == waiting {
            return;
        }
        let player = server.get_all_players().into_iter().find(|p| p.get_name() == name);
        let entities = match &player {
            Some(p) if p.get_world().get_dimension() == dim => p.as_entity().get_nearby_entities(4.0, 4.0, 4.0),
            // Gone in the meantime: the shovel goes all the same
            _ => server.get_all_worlds().into_iter().find(|w| w.get_dimension() == dim).map(|w| w.get_entities()).unwrap_or_default(),
        };
        let mut from_hand = entities
            .into_iter()
            .filter(|x| matches!(x.get_type(), EntityType::Item) && land::thrown_from(hand, x.get_position(), x.get_velocity()));
        if let (Some(shovel), None) = (from_hand.next(), from_hand.next()) {
            shovel.remove();
            on_mouse().retain(|who| *who != name);
            if let Some(p) = &player {
                shovel_gone(p);
            }
        }
    });
}

/// MINEVATES PATCH: who took the claim shovel with the mouse in their own inventory, for `shovel_in_click`.
static ON_MOUSE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn on_mouse() -> MutexGuard<'static, Vec<String>> {
    ON_MOUSE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many slots of a window come before the ones of the player. `None` = the player's own inventory.
fn slots_before(window: Option<Screen>) -> i16 {
    match window {
        None | Some(Screen::Generic9x1 | Screen::Generic3x3 | Screen::Crafter3x3) => 9,
        Some(Screen::Generic9x2) => 18,
        Some(Screen::Generic9x3 | Screen::ShulkerBox) => 27,
        Some(Screen::Generic9x4) => 36,
        Some(Screen::Generic9x5) => 45,
        Some(Screen::Generic9x6) => 54,
        Some(Screen::Crafting) => 10,
        Some(Screen::BrewingStand | Screen::Hopper) => 5,
        Some(Screen::Loom | Screen::Smithing) => 4,
        Some(Screen::Enchantment | Screen::Stonecutter) => 2,
        Some(Screen::Beacon) => 1,
        // It shows no slot of the player
        Some(Screen::Lectern) => i16::MAX,
        Some(_) => 3,
    }
}

/// MINEVATES PATCH: is the claim shovel in the slot clicked, and is it on the mouse? Pumpkin hands the two items to the
/// first plugin that listens to the click only: every other one gets `None`, and which one is first depends on the
/// plugins installed. So without them the slot is looked up in the inventory, and the mouse is remembered from the click
/// that took the shovel. In the window of a chest the shovel cannot be taken with the mouse at all.
async fn shovel_in_click(e: &InventoryClickEvent) -> (bool, bool) {
    if let Some(cursor) = &e.cursor {
        let on_slot = match &e.clicked_item {
            Some(item) => is_exclusive_shovel(item).await,
            None => false,
        };
        return (on_slot, is_exclusive_shovel(cursor).await);
    }
    let slot = land::inventory_slot(slots_before(e.window_type), e.raw_slot);
    let on_slot = is_shovel(slot.and_then(|s| e.player.get_inventory_item(s))).await;
    let has_one = has_exclusive_shovel(&e.player).await;
    let name = e.player.get_name();
    let mut on_mouse = on_mouse();
    let on_cursor = on_mouse.contains(&name) && !has_one;
    if !on_cursor {
        on_mouse.retain(|who| *who != name);
        if on_slot && e.window_type.is_none() && matches!(e.click_type, ClickType::Left | ClickType::Right) {
            on_mouse.push(name);
        }
    }
    (on_slot, on_cursor)
}

/// MINEVATES PATCH: with the window closed nothing is on the mouse any more.
struct OnInventoryClose;
impl EventHandler<InventoryCloseEvent> for OnInventoryClose {
    async fn handle(&self, _server: Server, event: EventRef<'_, InventoryCloseEvent>) {
        let Ok(e) = event.get() else { return };
        if !on_mouse().is_empty() {
            let name = e.player.get_name();
            on_mouse().retain(|who| *who != name);
        }
    }
}

refuses!(OnInventoryClick, InventoryClickEvent, on_inventory_click);
/// MINEVATES PATCH: the claim shovel goes nowhere but the player's own slots: no container, furnace or 2x2 craft grid.
/// Thrown out of the inventory, it is gone.
async fn on_inventory_click(_server: &Server, e: &InventoryClickEvent) -> bool {
    if e.cancelled {
        return false;
    }
    let (on_slot, on_cursor) = shovel_in_click(e).await;
    // Still on the cursor: the click before was the start of a drag inside the window, not a throw
    if on_cursor {
        forget_thrown(&e.player);
    }
    let hotbar = u8::try_from(e.hotbar_button).ok().filter(|&b| b < 9);
    let hotbar_exclusive = is_shovel(hotbar.and_then(|b| e.player.get_inventory_item(b))).await;
    // The F key over a slot swaps it with the off hand, as button 40
    let offhand_swap = e.hotbar_button == 40 && offhand_exclusive_shovel(&e.player).await;
    if on_slot && matches!(e.click_type, ClickType::Drop | ClickType::ControlDrop) {
        strip_exclusive_shovel(&e.player).await;
        shovel_gone(&e.player);
        return true;
    }
    if on_cursor && e.raw_slot == -999 {
        // The end of a drag comes as a middle click
        if matches!(e.click_type, ClickType::Left | ClickType::Right) {
            remove_thrown_shovel(&e.player);
        }
        return false;
    }
    if (on_slot || on_cursor || hotbar_exclusive || offhand_swap) && (e.window_type.is_some() || (0..=4).contains(&e.raw_slot)) {
        debug(&format!("{}: clique com a Pa de Terreno em outro inventario bloqueado", e.player.get_name()));
        c::action_bar(&e.player, "&7A Pa de Terreno nao pode ser guardada. Para se livrar dela, jogue fora");
        return true;
    }
    false
}

refuses!(OnSmelt, FurnaceSmeltEvent, on_smelt);
/// MINEVATES PATCH: the claim shovel never becomes a gold nugget: the furnace destroys it. It gets there without a click:
/// dropped by a full inventory when the window closes, or out of a bundle, and taken by a hopper. The event says only
/// "golden shovel" and not in which world, so the furnace is looked up at that position in each one: the one that has
/// just finished is burning, and Pumpkin put its cooking time back to 0 before the event.
async fn on_smelt(server: &Server, e: &FurnaceSmeltEvent) -> bool {
    if e.cancelled || land::short(&e.source_item) != "golden_shovel" {
        return false;
    }
    let mut found = false;
    for world in server.get_all_worlds() {
        let (furnace, finished) = match world.get_block_entity(e.block_pos) {
            Some(BlockEntityType::FurnaceBlockEntity(f)) => (f.get_container(), f.is_burning() && f.get_cooking_time_spent() == 0),
            Some(BlockEntityType::BlastingFurnaceBlockEntity(f)) => (f.get_container(), f.is_burning() && f.get_cooking_time_spent() == 0),
            _ => continue,
        };
        if finished && is_shovel(furnace.get_stack(0)).await {
            furnace.set_stack(0, None).await;
            found = true;
            debug(&format!("Pa de Terreno apagada na fornalha em {} {} {}", e.block_pos.x, e.block_pos.y, e.block_pos.z));
        }
    }
    found
}

refuses!(OnCrafter, CrafterCraftEvent, on_crafter);
/// MINEVATES PATCH: two shovels in a Crafter are "repaired" into a plain one, which does melt: it destroys them instead.
async fn on_crafter(_server: &Server, e: &CrafterCraftEvent) -> bool {
    if e.cancelled || land::short(&e.result.get_registry_key().await) != "golden_shovel" {
        return false;
    }
    let mut found = false;
    if let Some(BlockEntityType::CrafterBlockEntity(crafter)) = e.target_world.get_block_entity(e.block_pos) {
        let grid = crafter.get_container();
        for slot in 0..grid.get_size() {
            if is_shovel(grid.get_stack(slot)).await {
                grid.set_stack(slot, None).await;
                found = true;
            }
        }
    }
    found
}

/// MINEVATES PATCH: strip exclusive claim shovel on death (unless keepInventory) so it cannot drop into hoppers or graves.
struct OnDeath;
impl EventHandler<PlayerDeathEvent> for OnDeath {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerDeathEvent>) {
        let Ok(e) = event.get() else { return };
        if !e.cancelled
            && !e.keep_inventory
            && !matches!(e.player.get_world().get_game_rule(GameRule::KeepInventory), GameRuleValue::Bool(true))
        {
            strip_exclusive_shovel(&e.player).await;
        }
    }
}

/// MINEVATES PATCH: clear optional client-side center markers on respawn so they resync cleanly.
struct OnRespawn;
impl EventHandler<PlayerRespawnEvent> for OnRespawn {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerRespawnEvent>) {
        let Ok(e) = event.get() else { return };
        if let Some(st) = try_lock().as_mut().and_then(|g| g.as_mut()) {
            if let Some(session) = st.sessions.get_mut(&key(&e.player)) {
                session.center_marks.clear();
                session.drawn = None;
                // The client dropped the line blocks: they are sent again once it has the chunks, as after a teleport
                session.last_pos = None;
                session.suppressed_centers.clear();
            }
        }
    }
}

/// MINEVATES PATCH: clear optional client-side center markers and stale resize on world change.
struct OnWorldChange;
impl EventHandler<PlayerChangedWorldEvent> for OnWorldChange {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerChangedWorldEvent>) {
        let Ok(e) = event.get() else { return };
        if let Some(st) = try_lock().as_mut().and_then(|g| g.as_mut()) {
            if let Some(session) = st.sessions.get_mut(&key(&e.player)) {
                clear_center_marks(&e.player, session);
                session.suppressed_centers.clear();
                session.resize = None;
            }
        }
    }
}

/// MINEVATES PATCH: `/trust` and the other old commands are hidden, not gone.
struct OnOldCommand;
impl EventHandler<PlayerCommandPreprocessEvent> for OnOldCommand {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerCommandPreprocessEvent>) {
        let Ok(e) = event.get() else { return };
        // A player at the login prompt types a password: never touch that line
        if e.cancelled || c::awaiting_login(&e.player).await {
            return;
        }
        if let Some(line) = land::old_command(&e.command)
            && event.update(|e| e.command = line).is_err()
        {
            c::log_info("an old command could not be translated");
        }
    }
}

struct OnLeave;
impl EventHandler<PlayerLeaveEvent> for OnLeave {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerLeaveEvent>) {
        let Ok(e) = event.get() else { return };
        if let Some(st) = try_lock().as_mut().and_then(|g| g.as_mut()) {
            let k = key(&e.player);
            st.sessions.remove(&k);
            st.ignoring.remove(&k);
        }
    }
}

pub(super) fn register(context: &Context) {
    // Blocking: these cancel
    context.register_event_handler(OnBreak, EventPriority::Normal, true);
    context.register_event_handler(OnPlace, EventPriority::Normal, true);
    context.register_event_handler(OnInteract, EventPriority::Normal, true);
    context.register_event_handler(OnDrop, EventPriority::Normal, true);
    context.register_event_handler(OnInventoryClick, EventPriority::Normal, true);
    context.register_event_handler(OnInventoryClose, EventPriority::Normal, true);
    context.register_event_handler(OnSmelt, EventPriority::Normal, true);
    context.register_event_handler(OnCrafter, EventPriority::Normal, true);
    context.register_event_handler(OnBucketEmpty, EventPriority::Normal, true);
    context.register_event_handler(OnBucketFill, EventPriority::Normal, true);
    context.register_event_handler(OnSign, EventPriority::Normal, true);
    context.register_event_handler(OnSpawnEgg, EventPriority::Normal, true);
    context.register_event_handler(OnEntityExplode, EventPriority::Normal, true);
    context.register_event_handler(OnBlockExplode, EventPriority::Normal, true);
    context.register_event_handler(OnFlow, EventPriority::Normal, true);
    context.register_event_handler(OnPistonOut, EventPriority::Normal, true);
    context.register_event_handler(OnPistonIn, EventPriority::Normal, true);
    context.register_event_handler(OnBurn, EventPriority::Normal, true);
    context.register_event_handler(OnSpread, EventPriority::Normal, true);
    context.register_event_handler(OnHit, EventPriority::Normal, true);
    context.register_event_handler(OnUseEntity, EventPriority::Normal, true);
    context.register_event_handler(OnFeed, EventPriority::Normal, true);
    context.register_event_handler(OnLaunch, EventPriority::Normal, false);
    context.register_event_handler(OnDeath, EventPriority::Normal, true);
    context.register_event_handler(OnRespawn, EventPriority::Normal, false);
    context.register_event_handler(OnWorldChange, EventPriority::Normal, false);
    // Last, so an alias of Basics to an old command works too
    context.register_event_handler(OnOldCommand, EventPriority::Lowest, true);
    context.register_event_handler(OnLeave, EventPriority::Normal, false);
}
