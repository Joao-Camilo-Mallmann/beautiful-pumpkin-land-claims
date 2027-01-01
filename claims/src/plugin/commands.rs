//! Command handlers and native Brigadier registration for Claims. MINEVATES PATCH: split out of `plugin.rs`.
use mcsv_common as c;
use pumpkin_plugin_api::command::{
    ArgumentType, Command, CommandError, CommandNode, CommandSender, CommandSuggestion, CommandSuggestions, ConsumedArgs, StringType, SuggestionRequest,
};
use pumpkin_plugin_api::commands::{CommandHandler, CommandSuggestionHandler};
use pumpkin_plugin_api::player::Player;
use pumpkin_plugin_api::text::TextComponent;
use pumpkin_plugin_api::{Context, Server};

use crate::land::{self, Claim};
use crate::lang::Lang;

use super::tool::{claim_shovel, has_exclusive_shovel, holding_exclusive_shovel};
use super::visual::{clear_center_marks, show};
use super::{ADMIN_VERBS, Answers, NS, PREFIX, Pending, State, VERSION, describe, free, is_admin, key, lang_of, load, problem, try_lock};

fn valid_target(name: &str) -> bool {
    name == land::PUBLIC || name == land::CLAN || ((1..=32).contains(&name.len()) && name.chars().all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.'))
}

/// MINEVATES PATCH: seconds the `/claim max` preview waits for `/claim confirm`, and the question of `/claim delete` for
/// its answer.
const PENDING_SECS: u64 = 60;

/// MINEVATES PATCH: seconds between two `/claim shovel`. Short: the shovel is disposable, and nobody can pile them up.
const TOOL_SECS: u64 = 5;

/// MINEVATES PATCH: a chat line with its `[[label|/command|what it does]]` parts as buttons. A command ending in a space
/// still needs a word from the player, so it goes to the chat box instead of running.
pub(super) fn rich(l: &Lang, text: &str) -> TextComponent {
    let mut parts = text.split("[[");
    let mut out = TextComponent::text("").add_child(c::color(parts.next().unwrap_or_default()));
    for part in parts {
        let Some((button, rest)) = part.split_once("]]") else { continue };
        let (label, cmd) = button.split_once('|').unwrap_or((button, ""));
        let (cmd, what) = cmd.split_once('|').unwrap_or((cmd, ""));
        let label = c::color(label);
        let button = if cmd.ends_with(' ') { label.click_suggest_command(cmd) } else { label.click_run_command(cmd) };
        out = out.add_child(button.hover_show_text(c::color(&if what.is_empty() { l.t("button-hint", &[("cmd", &cmd)]) } else { format!("&f{cmd}\n&7{what}") })));
        if !rest.is_empty() {
            out = out.add_child(c::color(rest));
        }
    }
    out
}

/// MINEVATES PATCH: create a claim between two corners and say what it cost and what comes next.
fn create(st: &mut State, ans: &mut Answers, p: &Player, k: &str, dim: &str, a: (i32, i32), b: (i32, i32)) -> Vec<String> {
    let l = lang_of(Some(p));
    let left = free(st, k);
    let Some(allowed) = ans.area(k, dim, a, b) else { return Vec::new() };
    match allowed.and_then(|()| st.book.create(&st.cfg, k, &p.get_name(), dim, a, b, left, c::now_secs())) {
        Ok(id) => {
            st.dirty = true;
            st.ledgers.entry(k.to_owned()).or_default().name = p.get_name();
            let Some(cl) = st.book.claims.iter().find(|cl| cl.id == id).cloned() else { return Vec::new() };
            show(st, p, &cl);
            let (w, d) = (cl.x2 - cl.x1 + 1, cl.z2 - cl.z1 + 1);
            vec![land::created_text(&l, w, d, free(st, k))]
        }
        Err(e) => vec![problem(&l, &e)],
    }
}

/// MINEVATES PATCH: remove a claim and everything the player still has on the screen about it.
fn remove(st: &mut State, player: Option<&Player>, id: u64) -> Option<String> {
    let cl = st.book.remove(id)?;
    st.dirty = true;
    if let Some(p) = player
        && let Some(session) = st.sessions.get_mut(&key(p))
    {
        session.pinned.remove(&cl.id);
        clear_center_marks(p, session);
    }
    let l = lang_of(player);
    Some(l.t("deleted", &[("claim", &describe(&l, &cl))]))
}

/// Does nothing while `ans` still has something to ask: call it again then.
fn run(st: &mut State, ans: &mut Answers, server: &Server, sender: &CommandSender, verb: &str, w: &[String]) -> Vec<String> {
    let player = c::sender_player(sender);
    let l = &lang_of(player.as_ref());
    let arg = w.first().map_or("", String::as_str);
    let ingame = || vec![l.s("ingame-only")];
    let no_claim = || vec![l.s("no-claim")];
    // Where the sender stands, and the claim there if it is theirs to manage
    let spot = player.as_ref().map(|p| {
        let (pos, dim) = (p.get_position(), p.get_world().get_dimension());
        (key(p), dim, pos.0.floor() as i32, pos.2.floor() as i32)
    });
    let mine = |st: &State| -> Option<u64> {
        let (k, dim, x, z) = spot.as_ref()?;
        st.book.at(dim, *x, *z).filter(|cl| &cl.owner == k || st.ignoring.contains(k)).map(|cl| cl.id)
    };
    match verb {
        "claim" => {
            let (Some(p), Some((k, dim, x, z))) = (&player, &spot) else { return ingame() };
            // MINEVATES PATCH: everything a player does with claims is a word after /claim; the old commands still work.
            let rest = w.get(1..).unwrap_or_default();
            match arg {
                "help" => return vec![l.s("help")],
                "" => return vec![land::menu_text(l, free(st, k), mine(st).is_some())],
                "info" => return run(st, ans, server, sender, "claiminfo", &[]),
                "list" => return run(st, ans, server, sender, "claimslist", &[]),
                "explosions" => return run(st, ans, server, sender, "claimexplosions", &[]),
                "friend" => {
                    let verb = match rest.get(1).map(String::as_str) {
                        None | Some("build") => "trust",
                        Some("chests") => "containertrust",
                        Some("doors") => "accesstrust",
                        Some(_) => "",
                    };
                    let Some(who) = rest.first().filter(|_| !verb.is_empty()) else { return vec![l.s("friend-usage")] };
                    return run(st, ans, server, sender, verb, &[who.clone()]);
                }
                "remove" => {
                    let Some(who) = rest.first() else { return vec![l.s("remove-usage")] };
                    return run(st, ans, server, sender, "untrust", &[who.clone()]);
                }
                "delete" if rest.first().is_some_and(|s| s == "all") => {
                    if rest.get(1).is_some_and(|s| s == "confirm") {
                        return run(st, ans, server, sender, "abandonallclaims", &["confirm".to_owned()]);
                    }
                    let n = st.book.claims.iter().filter(|cl| &cl.owner == k).count();
                    return vec![if n == 0 { l.s("delete-all-none") } else { l.t("delete-all-ask", &[("n", &n)]) }];
                }
                "delete" => {
                    let now = c::now_secs();
                    let here = mine(st);
                    if rest.first().is_some_and(|s| s == "confirm") {
                        // The answer counts only for the claim of the question, and only while standing in it
                        let asked = st.sessions.get(k).and_then(|s| s.deleting).filter(|(_, _, until)| *until > now).map(|(id, rect, _)| (id, rect));
                        let Some((id, rect)) = asked.filter(|(id, _)| rest.get(1).is_none_or(|said| *said == id.to_string())) else {
                            return vec![l.s("delete-expired")];
                        };
                        if here != Some(id) {
                            return vec![l.s("delete-left")];
                        }
                        if let Some(session) = st.sessions.get_mut(k) {
                            session.deleting = None;
                        }
                        if st.book.claims.iter().any(|cl| cl.id == id && (cl.x1, cl.z1, cl.x2, cl.z2) != rect) {
                            return vec![l.s("delete-changed")];
                        }
                        return remove(st, Some(p), id).map_or_else(no_claim, |line| vec![line]);
                    }
                    let Some(cl) = here.and_then(|id| st.book.claims.iter().find(|cl| cl.id == id)) else { return no_claim() };
                    st.sessions.entry(k.clone()).or_default().deleting = Some((cl.id, (cl.x1, cl.z1, cl.x2, cl.z2), now + PENDING_SECS));
                    return vec![land::delete_text(l, cl)];
                }
                "confirm" => {
                    let now = c::now_secs();
                    let shown = st.sessions.get(k).and_then(|s| s.pending.as_ref()).filter(|q| q.until > now && &q.dim == dim).map(|q| q.rect);
                    let Some(rect) = shown else {
                        return vec![l.s("confirm-nothing")];
                    };
                    if rest.first().is_some_and(|said| *said != land::preview_code(dim, rect)) {
                        return vec![l.s("confirm-old")];
                    }
                    let (a, b) = ((rect.0, rect.1), (rect.2, rect.3));
                    if ans.area(k, dim, a, b).is_none() {
                        return Vec::new();
                    }
                    if let Some(session) = st.sessions.get_mut(k) {
                        session.pending = None;
                    }
                    return create(st, ans, p, k, dim, a, b);
                }
                _ => {}
            }
            // MINEVATES PATCH: /claim shovel gives the dedicated unbreakable claim shovel into an empty main hand with a short cooldown.
            if arg == "shovel" {
                if ans.has_shovel {
                    return vec![l.s("shovel-have")];
                }
                let slot = p.get_selected_slot();
                if slot >= 9 || !ans.hand_empty {
                    return vec![l.s("hand-full")];
                }
                let now = c::now_secs();
                let last = st.ledgers.get(k).map_or(0, |l| l.last_tool);
                if now < last + TOOL_SECS {
                    let rem = last + TOOL_SECS - now;
                    return vec![l.t("shovel-wait", &[("n", &rem)])];
                }
                ans.give_shovel = Some(slot);
                let ledger = st.ledgers.entry(k.clone()).or_default();
                ledger.name = p.get_name();
                ledger.last_tool = now;
                st.dirty = true;
                return vec![l.s("shovel-given")];
            }
            // MINEVATES PATCH: /claim show toggles manual nearby claim visualization without holding the shovel.
            if arg == "show" {
                if !st.cfg.claim_lines {
                    return vec![l.s("borders-disabled")];
                }
                let holding = ans.holding;
                let session = st.sessions.entry(k.clone()).or_default();
                let on = !session.radar_on.unwrap_or(st.cfg.border_always);
                session.radar_on = Some(on);
                if !on {
                    session.pinned.clear();
                    if !holding {
                        clear_center_marks(p, session);
                    }
                }
                return vec![l.s(if on { "borders-on" } else { "borders-off" })];
            }
            // MINEVATES PATCH: /claim cancel clears active corner/resize selection; /claim max reports max square here.
            if arg == "cancel" {
                let had = if let Some(session) = st.sessions.get_mut(k) {
                    let a = session.first.take().is_some();
                    let b = session.resize.take().is_some();
                    let max = session.pending.take().is_some();
                    let delete = session.deleting.take().is_some();
                    clear_center_marks(p, session);
                    if delete && !(a || b || max) {
                        return vec![l.s("cancelled-delete")];
                    }
                    a || b || max
                } else {
                    false
                };
                return vec![l.s(if had { "cancelled" } else { "cancel-nothing" })];
            }
            // MINEVATES PATCH: /claim max draws the biggest claim that fits here and waits for /claim confirm.
            if arg == "max" {
                let now = c::now_secs();
                let left = free(st, k);
                if st.sessions.get(k).is_some_and(|s| now < s.last_max_at + 2) {
                    return vec![l.s("wait")];
                }
                let me = p.get_name();
                // No preview of a claim that would be refused for touching the spawn or the arena
                let res = match st.book.max_square_radius(&st.cfg, k, dim, *x, *z, left) {
                    Ok(ms) => {
                        let (a, b) = land::square_around(*x, *z, ms.side);
                        let Some(allowed) = ans.area(k, dim, a, b) else { return Vec::new() };
                        allowed.map(|()| ms)
                    }
                    Err(e) => Err(e),
                };
                let session = st.sessions.entry(k.clone()).or_default();
                session.last_max_at = now;
                session.pending = None;
                // Light up whoever is in the way, and up to 3 claims in all
                let mut near: Vec<Claim> = st.book.nearby(dim, *x, *z, st.cfg.view_radius).into_iter().take(3).cloned().collect();
                let blocker = res.as_ref().ok().and_then(|ms| ms.blocking_claim).and_then(|id| st.book.claims.iter().find(|cl| cl.id == id)).cloned();
                if let Some(cl) = &blocker
                    && !near.iter().any(|n| n.id == cl.id)
                {
                    near.truncate(2);
                    near.push(cl.clone());
                }
                for cl in &near {
                    show(st, p, cl);
                }
                return vec![match res {
                    Ok(ms) => {
                        let ((x1, z1), (x2, z2)) = land::square_around(*x, *z, ms.side);
                        let session = st.sessions.entry(k.clone()).or_default();
                        (session.first, session.resize) = (None, None);
                        session.pending = Some(Pending { dim: dim.clone(), rect: (x1, z1, x2, z2), until: now + PENDING_SECS });
                        land::max_fits_text(l, &ms, blocker.as_ref().map(|cl| cl.owner_name.as_str()), &me, left, &land::preview_code(dim, (x1, z1, x2, z2)))
                    }
                    Err(land::Problem::Overlaps(who)) => {
                        let own = who.eq_ignore_ascii_case(&me);
                        let who: &[(&str, &dyn std::fmt::Display)] = &[("who", &who)];
                        if st.book.at(dim, *x, *z).is_some() {
                            land::max_blocked_text(l, &if own { l.s("why-inside-own") } else { l.t("why-inside", who) }, "tip-inside")
                        } else {
                            land::max_blocked_text(l, &if own { l.s("why-near-own") } else { l.t("why-near", who) }, "tip-near")
                        }
                    }
                    Err(land::Problem::NeedBlocks(n)) => land::max_blocked_text(l, &l.t("why-balance", &[("n", &l.num(n))]), "tip-balance"),
                    Err(land::Problem::TooNarrow(_) | land::Problem::TooSmall(_)) => land::max_blocked_text(l, &l.s("why-minimum"), "tip-balance"),
                    Err(land::Problem::Protected(id)) => land::max_blocked_text(l, &l.t("why-protected", &[("id", &id)]), "tip-protected"),
                    Err(land::Problem::TooMany(n)) => land::max_blocked_text(l, &l.t("why-too-many", &[("n", &n)]), "tip-too-many"),
                    Err(e) => problem(l, &e),
                }];
            }
            // MINEVATES PATCH: an unknown word used to create a claim of the default size
            let size = match (arg == "create", rest.first()) {
                (true, None) => Ok(st.cfg.claim_radius * 2 + 1),
                (true, Some(n)) => n.parse::<i32>(),
                (false, _) => arg.parse::<i32>(),
            };
            let Ok(size) = size else {
                return vec![l.t("not-understood", &[("typed", &w.join(" ").replace(['[', ']', '|', '&'], ""))])];
            };
            // MINEVATES PATCH: it used to be cut down to the limit, and the player paid for a claim they did not ask for
            if size > land::MAX_SIDE {
                return vec![l.t("too-big-asked", &[("max", &l.num(i64::from(land::MAX_SIDE)))])];
            }
            let (a, b) = land::square_around(*x, *z, size);
            create(st, ans, p, k, dim, a, b)
        }
        "abandonclaim" | "deleteclaim" => {
            if verb == "deleteclaim" && !ans.admin {
                return Vec::new();
            }
            let Some((_, dim, x, z)) = &spot else { return ingame() };
            let id = if verb == "deleteclaim" { st.book.at_id(dim, *x, *z) } else { mine(st) };
            // MINEVATES PATCH: the same removal as `/claim delete`
            id.and_then(|id| remove(st, player.as_ref(), id)).map_or_else(no_claim, |line| vec![line])
        }
        "abandonallclaims" => {
            let Some((k, ..)) = &spot else { return ingame() };
            if arg != "confirm" {
                return vec![l.s("delete-all-type")];
            }
            let n = st.book.remove_all(k);
            st.dirty = true;
            if let Some(p) = &player {
                if let Some(session) = st.sessions.get_mut(k) {
                    session.pinned.clear();
                    clear_center_marks(p, session);
                }
            }
            vec![l.t("delete-all-done", &[("n", &n)])]
        }
        "trust" | "containertrust" | "accesstrust" | "untrust" => {
            if spot.is_none() {
                return ingame();
            }
            let Some(id) = mine(st) else { return no_claim() };
            let target = match arg.to_lowercase() {
                t if t == "clan" => land::CLAN.to_owned(),
                t => t,
            };
            if target.is_empty() || !(valid_target(&target) || (verb == "untrust" && target == "all")) {
                let new = if verb == "untrust" { "remove" } else { "friend" };
                return vec![l.t("name-usage", &[("verb", &new)])];
            }
            let Some(cl) = st.book.get_mut(id) else { return no_claim() };
            let line = match verb {
                "untrust" if target == "all" => {
                    cl.trust.clear();
                    l.s("friends-cleared")
                }
                "untrust" => {
                    cl.trust.remove(&target);
                    l.t("friend-removed", &[("who", &target.trim_start_matches('#'))])
                }
                _ => {
                    let (level, what) = match verb {
                        "trust" => (land::BUILD, "can-build"),
                        "containertrust" => (land::CONTAINER, "can-chests"),
                        _ => (land::ACCESS, "can-doors"),
                    };
                    cl.trust.insert(target.clone(), level);
                    l.t(what, &[("who", &if target == land::CLAN { l.s("clan-members") } else { target })])
                }
            };
            st.dirty = true;
            vec![line]
        }
        "trustlist" | "claiminfo" => {
            let Some((_, dim, x, z)) = &spot else { return ingame() };
            let Some(cl) = st.book.at(dim, *x, *z).cloned() else {
                return vec![l.s("nobody")];
            };
            let names = |level: u8| cl.trust.iter().filter(|(_, l)| **l == level).map(|(n, _)| if n == land::CLAN { "clan" } else { n.as_str() }).collect::<Vec<_>>().join(", ");
            // MINEVATES PATCH: one labelled fact per line
            let mut text = l.t(
                "info",
                &[
                    ("owner", &cl.owner_name), ("w", &(cl.x2 - cl.x1 + 1)), ("d", &(cl.z2 - cl.z1 + 1)), ("area", &l.num(cl.area())),
                    ("x1", &cl.x1), ("z1", &cl.z1), ("x2", &cl.x2), ("z2", &cl.z2),
                ],
            );
            for (level, label) in [(land::BUILD, "info-build"), (land::CONTAINER, "info-chests"), (land::ACCESS, "info-doors")] {
                let list = names(level);
                if !list.is_empty() {
                    text.push_str(&l.t(label, &[("names", &list)]));
                }
            }
            if cl.trust.is_empty() {
                text.push_str(&l.s("info-alone"));
            }
            if cl.explosions {
                text.push_str(&l.s("info-explosions"));
            }
            if let Some(p) = &player {
                show(st, p, &cl);
            }
            vec![text]
        }
        "claimslist" | "claimlist" => {
            let Some((k, ..)) = &spot else { return ingame() };
            let own: Vec<&Claim> = st.book.claims.iter().filter(|cl| &cl.owner == k).collect();
            let mut text = l.t("list", &[("n", &own.len()), ("left", &l.num(free(st, k))), ("used", &l.num(st.book.used(k)))]);
            for cl in own {
                text.push_str(&l.t(
                    "list-line",
                    &[("w", &(cl.x2 - cl.x1 + 1)), ("d", &(cl.z2 - cl.z1 + 1)), ("x", &((cl.x1 + cl.x2) / 2)), ("z", &((cl.z1 + cl.z2) / 2))],
                ));
                if land::short(&cl.dim) != "overworld" {
                    text.push_str(&l.t("list-world", &[("world", &land::short(&cl.dim))]));
                }
            }
            vec![text]
        }
        "claimexplosions" => {
            if spot.is_none() {
                return ingame();
            }
            let Some(cl) = mine(st).and_then(|id| st.book.get_mut(id)) else { return no_claim() };
            cl.explosions = !cl.explosions;
            let on = cl.explosions;
            st.dirty = true;
            vec![l.s(if on { "explosions-on" } else { "explosions-off" })]
        }
        "ignoreclaims" => {
            if !ans.admin {
                return Vec::new();
            }
            let Some((k, ..)) = &spot else { return ingame() };
            let on = if st.ignoring.remove(k) { false } else { st.ignoring.insert(k.clone()) };
            vec![l.s(if on { "staff-ignoring-on" } else { "staff-ignoring-off" })]
        }
        "adjustclaimblocks" => {
            if !ans.admin {
                return Vec::new();
            }
            let (Some(target), Some(amount)) = (w.first(), w.get(1).and_then(|s| s.parse::<i64>().ok())) else {
                return vec![l.s("staff-blocks-usage")];
            };
            let k = match server.get_player_by_name(target) {
                Some(p) => {
                    st.ledgers.entry(key(&p)).or_default().name = p.get_name();
                    Some(key(&p))
                }
                None => st.ledgers.iter().find(|(_, l)| l.name.eq_ignore_ascii_case(target)).map(|(k, _)| k.clone()),
            };
            let Some(k) = k else { return vec![l.t("staff-no-player", &[("who", target)])] };
            let ledger = st.ledgers.entry(k.clone()).or_default();
            ledger.bonus = (ledger.bonus + amount.clamp(-10_000_000, 10_000_000)).clamp(-10_000_000, 10_000_000);
            st.dirty = true;
            vec![l.t("staff-blocks", &[("who", target), ("left", &l.num(free(st, &k)))])]
        }
        "transferclaim" => {
            if !ans.admin {
                return Vec::new();
            }
            let Some((_, dim, x, z)) = &spot else { return ingame() };
            let Some(to) = server.get_player_by_name(arg) else { return vec![l.t("staff-not-online", &[("who", &arg)])] };
            let Some(cl) = st.book.at_id(dim, *x, *z).and_then(|id| st.book.get_mut(id)) else { return no_claim() };
            cl.owner = key(&to);
            cl.owner_name = to.get_name();
            st.dirty = true;
            vec![l.t("staff-transferred", &[("who", &to.get_name())])]
        }
        "reload" => {
            if !ans.admin {
                return Vec::new();
            }
            st.cfg = load();
            // MINEVATES PATCH: the size in the shovel bar was worked out with the old file
            for session in st.sessions.values_mut() {
                session.last_max_sq = None;
            }
            // The language may be another one now
            vec![lang_of(player.as_ref()).s("reloaded")]
        }
        "version" => vec![format!("&fClaims {VERSION}")],
        _ => match &spot {
            Some((k, ..)) => vec![land::menu_text(l, free(st, k), mine(st).is_some())],
            None => ingame(),
        },
    }
}

/// One of the commands; `"claims"` takes the verb from the first word.
struct Cmd {
    verb: &'static str,
    fixed: Option<&'static str>,
    arg_key: &'static str,
}

impl Cmd {
    const fn plain(verb: &'static str, arg_key: &'static str) -> Self {
        Self { verb, fixed: None, arg_key }
    }

    const fn fixed(verb: &'static str, fixed: &'static str) -> Self {
        Self { verb, fixed: Some(fixed), arg_key: "args" }
    }
}

impl CommandHandler for Cmd {
    async fn handle(&self, sender: CommandSender, server: Server, args: ConsumedArgs) -> Result<i32, CommandError> {
        let mut w = c::words(&args, self.arg_key);
        let verb = if self.verb == NS {
            if let Some(sub) = self.fixed {
                sub.to_owned()
            } else if w.is_empty() {
                String::new()
            } else {
                w.remove(0).to_lowercase()
            }
        } else {
            if let Some(arg) = self.fixed {
                w.insert(0, arg.to_owned());
            }
            self.verb.to_owned()
        };
        if verb == "claim" {
            w = land::in_english(&w);
        }
        let player = c::sender_player(&sender);
        let l = lang_of(player.as_ref());
        let mut ans = Answers { admin: (ADMIN_VERBS.contains(&verb.as_str()) || verb == "reload") && is_admin(&sender).await, ..Answers::default() };
        if let Some(p) = player.as_ref().filter(|_| verb == "claim") {
            match w.first().map(String::as_str) {
                Some("shovel") => {
                    ans.has_shovel = has_exclusive_shovel(p).await;
                    ans.hand_empty = c::game::is_empty(&p.get_inventory_item(p.get_selected_slot())).await;
                }
                Some("show") => ans.holding = holding_exclusive_shovel(p).await,
                _ => {}
            }
        }
        let mut lines = vec![l.s("wait")];
        // Again when the regions plugin had to be asked, and once more if the player took a step meanwhile
        for _ in 0..4 {
            let out = {
                let Some(mut guard) = try_lock() else { return Ok(0) };
                let Some(st) = guard.as_mut() else { return Ok(0) };
                run(st, &mut ans, &server, &sender, &verb, &w)
            };
            if !ans.fetch().await {
                lines = out;
                break;
            }
        }
        if let (Some(slot), Some(p)) = (ans.give_shovel, &player) {
            let shovel = claim_shovel(&l).await;
            // Looked at again right before: something may have been picked up into the hand
            if c::game::is_empty(&p.get_inventory_item(slot)).await {
                p.set_inventory_item(slot, Some(shovel)).await;
            } else {
                lines = vec![l.s("hand-full")];
            }
        }
        for line in lines {
            super::debug(&format!("resposta: {}", c::plain(&land::unmark(&line)).replace('\n', " |")));
            sender.send_message(rich(&l, &format!("{PREFIX}{line}")));
        }
        Ok(1)
    }
}

/// What Tab offers for the word after `friend`, `remove` and `delete`.
enum Tab {
    Friend,
    Remove,
    Delete,
}

impl CommandSuggestionHandler for Tab {
    async fn suggest(&self, sender: CommandSender, server: Server, request: SuggestionRequest) -> CommandSuggestions {
        let typed = request.remaining.as_str();
        let player = c::sender_player(&sender);
        let values = match self {
            Self::Friend => {
                let online: Vec<String> = server.get_all_players().iter().map(Player::get_name).collect();
                land::suggest_friend(typed, &online, &player.map_or_else(String::new, |p| p.get_name()))
            }
            Self::Remove => player.map_or_else(Vec::new, |p| {
                let (k, pos, dim) = (key(&p), p.get_position(), p.get_world().get_dimension());
                let guard = try_lock();
                let Some(st) = guard.as_ref().and_then(|g| g.as_ref()) else { return Vec::new() };
                let here = st.book.at(&dim, pos.0.floor() as i32, pos.2.floor() as i32);
                // Who has a permission is for the owner to see
                land::suggest_remove(typed, here.filter(|cl| cl.owner == k || st.ignoring.contains(&k)))
            }),
            Self::Delete => if "all".starts_with(&typed.to_lowercase()) { vec!["all".to_owned()] } else { Vec::new() },
        };
        CommandSuggestions {
            start: request.start,
            length: u32::try_from(typed.len()).unwrap_or(0),
            values: values.into_iter().map(|value| CommandSuggestion { value, tooltip: None }).collect(),
        }
    }
}

pub(super) async fn register(context: &Context) {
    let greedy = |name: &str| CommandNode::argument(name, &ArgumentType::String(StringType::Greedy));
    let mut root = Command::new(&[NS.to_owned()], "Land claims. Use /claim help").execute(Cmd::plain(NS, "args"));
    // MINEVATES PATCH: Tab after `/claims` does not teach the old verbs; `/claims trust <name>` and the others still work
    // through the free text below, and players are shown `/claim`.
    root = root.then(CommandNode::literal("version").execute(Cmd::fixed(NS, "version")));
    root = root.then(greedy("args").execute(Cmd::plain(NS, "args")));
    context.register_command(root, format!("{NS}:claim")).await;

    // MINEVATES PATCH: the one command players are shown; the old ones are caught by `OnOldCommand`, and the Portuguese
    // words by the free text at the end (`land::in_english`)
    let mut cmd = Command::new(&["claim".to_owned()], "Protects your base. All commands: /claim help").execute(Cmd::plain("claim", "args"));
    for lit in ["help", "max", "cancel", "shovel", "show", "info", "list", "explosions"] {
        cmd = cmd.then(CommandNode::literal(lit).execute(Cmd::fixed("claim", lit)));
    }
    for (lit, arg_key, tab) in [
        ("create", "size", None),
        ("friend", "player", Some(Tab::Friend)),
        ("remove", "player", Some(Tab::Remove)),
        ("delete", "all", Some(Tab::Delete)),
        ("confirm", "preview", None),
    ] {
        let mut arg = greedy(arg_key).execute(Cmd { verb: "claim", fixed: Some(lit), arg_key });
        if let Some(tab) = tab {
            arg = arg.suggest(tab);
        }
        cmd = cmd.then(CommandNode::literal(lit).execute(Cmd::fixed("claim", lit)).then(arg));
    }
    cmd = cmd.then(greedy("size").execute(Cmd::plain("claim", "size")));
    context.register_command(cmd, format!("{NS}:claim")).await;
    for verb in ADMIN_VERBS {
        let about = match *verb {
            "deleteclaim" => "Staff: deletes the claim you stand in",
            "ignoreclaims" => "Staff: turns changing any claim on or off",
            "adjustclaimblocks" => "Staff: changes the claim blocks of a player",
            _ => "Staff: gives the claim to another player",
        };
        let cmd = Command::new(&[(*verb).to_owned()], about)
            .execute(Cmd::plain(verb, "args"))
            .then(greedy("args").execute(Cmd::plain(verb, "args")));
        context.register_command(cmd, format!("{NS}:admin")).await;
    }
}
