// Driver for the Zaun M4 interop PoC. Started by run.sh inside the isolated namespace.
import { writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { Chat, sleep, newItems, msgContentOf, b64url } from "./lib.mjs";

const WORK = process.env.INTEROP_WORK_DIR;
const LOGS = `${WORK}/logs`;
const ports = Object.fromEntries(process.env.WS_PORTS.split(",").map((kv) => kv.split("=")));
const steps = process.argv.slice(2).length ? process.argv.slice(2) : ["servers", "direct", "channel", "pq", "sizes", "history"];
const results = { started: new Date().toISOString(), steps: {} };
const save = () => writeFileSync(`${WORK}/results.json`, JSON.stringify(results, null, 2));
const say = (...a) => console.log(`[${new Date().toISOString().slice(11, 19)}]`, ...a);
const j = (x) => JSON.stringify(x);

const C = {};
for (const [name, port] of Object.entries(ports)) C[name] = new Chat(name, port, LOGS);
await Promise.all(Object.values(C).map((c) => c.connect()));
say("connected to", Object.keys(C).join(", "));

const state = {};

// ---------------------------------------------------------------------------------------
async function stepServers() {
  const r = {};
  const PRESET = /simplex\.im|simplexonflux\.com|\.onion/i;
  for (const [name, c] of Object.entries(C)) {
    const user = await c.cmd("/user");
    const userId = user?.user?.userId;
    const servers = await c.cmd(`/_servers ${userId}`);
    const relays = await c.cmd("/relays");
    const text = j(servers) + j(relays);
    r[name] = {
      userId,
      userChatRelay: user?.user?.userChatRelay,
      presetHostMentioned: PRESET.test(text),
      servers,
      relays,
    };
    say(name, "userId", userId, "preset host mentioned in server/relay lists:", PRESET.test(text));
  }
  results.steps.servers = r;
  state.userId = Object.fromEntries(Object.entries(r).map(([n, v]) => [n, v.userId]));
}

// ---------------------------------------------------------------------------------------
async function connectDirect(a, b) {
  const inv = await C[a].cmd(`/_connect ${state.userId[a]}`);
  const link = inv?.connLinkInvitation?.connFullLink;
  if (!link) throw new Error(`no invitation link: ${j(inv)}`);
  const ma = C[a].mark(), mb = C[b].mark();
  const joined = await C[b].cmd(`/_connect ${state.userId[b]} ${link}`);
  const ea = await C[a].waitFor((e) => e?.type === "contactConnected", { since: ma });
  const eb = await C[b].waitFor((e) => e?.type === "contactConnected", { since: mb });
  return { inv: inv?.type, joined: joined?.type, aContact: ea?.contact, bContact: eb?.contact };
}

async function sendAndReceive(from, to, sendCmd, fromChatPred) {
  const m = C[to].mark();
  const sent = await C[from].cmd(sendCmd);
  const rcv = await C[to].waitFor((e) => newItems(e).some(([ci]) => fromChatPred(ci)), { since: m, timeoutMs: 30000 });
  return { sent, rcv };
}

async function stepDirect() {
  const r = {};
  const conn = await connectDirect("alice", "bob");
  state.aliceBobId = conn.aContact?.contactId; // alice's contact id for bob
  state.bobAliceId = conn.bContact?.contactId;
  r.connect = { alicesContactIdForBob: state.aliceBobId, bobsContactIdForAlice: state.bobAliceId, ok: !!(conn.aContact && conn.bContact) };
  say("direct connected:", j(r.connect));

  // 1. smoke text
  const t = await sendAndReceive("alice", "bob", `/_send @${state.aliceBobId} text hello from alice`, (ci) => ci.type === "direct");
  r.text = {
    sentType: t.sent?.type,
    received: t.rcv ? newItems(t.rcv).map(([, it]) => msgContentOf(it)) : null,
  };
  say("smoke text:", j(r.text));

  // 2. unknown content type
  const payload = b64url(randomBytes(48));
  const mc = { type: "zaun.ev", text: "fallback", zaun: payload };
  state.directPayload = payload;
  const u = await sendAndReceive("alice", "bob", `/_send @${state.aliceBobId} json ${j([{ msgContent: mc }])}`, (ci) => ci.type === "direct");
  const sentItem = u.sent?.chatItems?.[0]?.chatItem;
  const rcvItem = u.rcv ? newItems(u.rcv)[0][1] : null;
  r.custom = {
    sentCmdJson: mc,
    sendResponseType: u.sent?.type,
    sendError: u.sent?.type !== "newChatItems" ? u.sent : undefined,
    senderStoredContent: sentItem?.content,
    receivedContent: rcvItem?.content,
    receivedItemText: rcvItem?.meta?.itemText,
    zaunPreserved: rcvItem?.content?.msgContent?.zaun === payload,
  };
  state.directSentItemId = sentItem?.meta?.itemId;
  state.directRcvItemId = rcvItem?.meta?.itemId;
  say("custom direct:", j(r.custom));

  // 2b. custom type with extra fields / unicode, to see whether unknown keys survive
  const mc2 = { type: "zaun.ev", text: "fallback ü ✓", zaun: b64url(randomBytes(32)), extra: { n: 1, arr: [1, "x"] }, a_key_first: true };
  const u2 = await sendAndReceive("alice", "bob", `/_send @${state.aliceBobId} json ${j([{ msgContent: mc2 }])}`, (ci) => ci.type === "direct");
  r.customExtraFields = { sent: mc2, received: u2.rcv ? newItems(u2.rcv)[0][1]?.content : null };
  say("custom direct extra:", j(r.customExtraFields));

  // 2c. edit and delete the custom item over a direct contact
  const mcEdit = { type: "zaun.ev", text: "fallback (edited)", zaun: b64url(randomBytes(48)) };
  const mb = C.bob.mark();
  const upd = await C.alice.cmd(`/_update item @${state.aliceBobId} ${state.directSentItemId} json ${j({ msgContent: mcEdit, mentions: {} })}`);
  const updEv = await C.bob.waitFor((e) => e?.type === "chatItemUpdated", { since: mb });
  r.customEdit = { sent: mcEdit, updateResponseType: upd?.type, updateError: upd?.type !== "chatItemUpdated" ? upd : undefined, bobEvent: updEv?.type, bobContent: updEv?.chatItem?.chatItem?.content };
  say("custom direct edit:", j(r.customEdit));
  const mb2 = C.bob.mark();
  const del = await C.alice.cmd(`/_delete item @${state.aliceBobId} ${state.directSentItemId} broadcast`);
  const delEv = await C.bob.waitFor((e) => e?.type === "chatItemsDeleted", { since: mb2 });
  r.customDelete = { deleteResponseType: del?.type, bobEvent: delEv?.type, bobDeletion: delEv?.chatItemDeletions };
  say("custom direct delete:", j({ del: del?.type, bob: delEv?.type }));

  // what bob has stored
  const hist = await C.bob.cmd(`/_get chat @${state.bobAliceId} count=10`);
  r.bobStoredItems = hist?.chat?.chatItems?.map((it) => ({ itemId: it.meta?.itemId, itemText: it.meta?.itemText, deleted: it.meta?.itemDeleted, content: it.content }));
  results.steps.direct = r;
}

// ---------------------------------------------------------------------------------------
const GROUP = "zaunpub";
const isGroupItemFor = (gid) => (ci) => ci.type === "group" && (gid === undefined || ci.groupInfo?.groupId === gid);
const eventTypes = (c, since) => c.events.slice(since).map((e) => e?.type);

async function joinChannel(name) {
  const c = C[name];
  const m = c.mark();
  const r = await c.cmd(`/c ${state.channelLink}`);
  const joined = await c.waitFor((e) => e?.type === "userJoinedGroup", { since: m, timeoutMs: 60000 });
  const gid = joined?.groupInfo?.groupId;
  return { connectResponse: r?.type, connectError: r?.type?.match(/error/i) ? r : undefined, joined: !!joined, groupId: gid, hostMember: joined?.hostMember?.localDisplayName, membership: joined?.groupInfo?.membership?.memberRole };
}

function summariseItem(it) {
  return { itemId: it?.meta?.itemId, itemText: it?.meta?.itemText, deleted: it?.meta?.itemDeleted, edited: it?.meta?.itemEdited, chatDir: it?.chatDir?.type, content: it?.content };
}

async function channelSend(cmdTail, receivers, label, { sign = false } = {}) {
  const marks = Object.fromEntries(receivers.map((n) => [n, C[n].mark()]));
  const sent = await C.alice.cmd(`/_send #${state.aliceGid}(as_group=on)${sign ? " sign=on" : ""} ${cmdTail}`);
  const out = { sendResponseType: sent?.type, senderItem: summariseItem(sent?.chatItems?.[0]?.chatItem) };
  if (sent?.type !== "newChatItems") out.sendError = sent;
  for (const n of receivers) {
    const ev = await C[n].waitFor((e) => newItems(e).some(([ci]) => isGroupItemFor(state.gid[n])(ci)), { since: marks[n], timeoutMs: 20000 });
    out[n] = ev ? summariseItem(newItems(ev).find(([ci]) => isGroupItemFor(state.gid[n])(ci))[1]) : "NOT RECEIVED within 20s";
  }
  say(label, j(out).slice(0, 1500));
  return out;
}

async function stepChannel() {
  const r = {};
  state.gid = {};
  // relay address (created on first start by --relay --headless --relay-address-server)
  const addr = await C.relay.cmd(`/_show_address ${state.userId.relay}`);
  const relayLink = addr?.contactLink?.connLinkContact?.connShortLink ?? addr?.contactLink?.connLinkContact?.connFullLink;
  r.relayAddress = { responseType: addr?.type, link: relayLink };
  if (!relayLink) throw new Error(`no relay address: ${j(addr)}`);
  say("relay address:", relayLink);

  const setRelays = await C.alice.cmd(`/relays name=relay ${relayLink}`);
  r.setRelays = setRelays?.type;
  const relaysNow = await C.alice.cmd(`/_servers ${state.userId.alice}`);
  r.aliceChatRelays = relaysNow?.userServers?.map((u) => u.chatRelays);
  say("alice /relays:", setRelays?.type, j(r.aliceChatRelays));

  const ma = C.alice.mark(), mr = C.relay.mark();
  const pg = await C.alice.cmd(`/public group relays=1 #${GROUP}`);
  r.publicGroup = { responseType: pg?.type, groupRelays: pg?.groupRelays, error: pg?.type?.match(/error/i) ? pg : undefined };
  state.aliceGid = pg?.groupInfo?.groupId;
  state.gid.alice = state.aliceGid;
  say("public group:", pg?.type, "gid", state.aliceGid);
  // wait until the relay has joined and the link lists an active relay
  const linkEv = await C.alice.waitFor((e) => e?.type === "groupLinkDataUpdated" && j(e.groupRelays ?? []).includes("active"), { since: ma, timeoutMs: 60000 });
  const relayJoin = await C.relay.waitFor((e) => e?.type === "userJoinedGroup" || (e?.groupInfo && j(e).includes(GROUP)), { since: mr, timeoutMs: 60000 });
  r.relayActive = { aliceEvent: linkEv?.type, groupRelays: linkEv?.groupRelays, relayEvent: relayJoin?.type };
  state.gid.relay = relayJoin?.groupInfo?.groupId;
  r.aliceEventsDuringCreate = eventTypes(C.alice, ma);
  r.relayEventsDuringCreate = eventTypes(C.relay, mr);
  say("relay active:", j(r.relayActive).slice(0, 400));

  const link = await C.alice.cmd(`/show link #${GROUP}`);
  state.channelLink = link?.groupLink?.connLinkContact?.connShortLink ?? link?.groupLink?.connLinkContact?.connFullLink;
  r.channelLink = { responseType: link?.type, link: state.channelLink, memberRole: link?.groupLink?.acceptMemberRole };
  say("channel link:", state.channelLink);

  // subscriber cath joins
  const mj = C.alice.mark();
  r.cathJoin = await joinChannel("cath");
  state.gid.cath = r.cathJoin.groupId;
  await sleep(3000);
  r.aliceEventsOnCathJoin = eventTypes(C.alice, mj);
  say("cath join:", j(r.cathJoin));

  // 1. normal text
  r.text = await channelSend("text hello channel", ["cath", "relay"], "channel text:");
  // 2. custom content type (unsigned)
  const payload = b64url(randomBytes(48));
  const mc = { type: "zaun.ev", text: "fallback channel", zaun: payload };
  r.custom = await channelSend(`json ${j([{ msgContent: mc }])}`, ["cath", "relay"], "channel custom:");
  r.custom.sent = mc;
  r.custom.zaunPreservedAtCath = r.custom.cath?.content?.msgContent?.zaun === payload;
  r.custom.zaunPreservedAtRelay = r.custom.relay?.content?.msgContent?.zaun === payload;
  state.customItemId = r.custom.senderItem?.itemId;
  // 3. custom content type, signed by the owner (sign=on)
  const mcS = { type: "zaun.ev", text: "fallback signed", zaun: b64url(randomBytes(48)) };
  r.customSigned = await channelSend(`json ${j([{ msgContent: mcS }])}`, ["cath", "relay"], "channel custom signed:", { sign: true });
  r.customSigned.sent = mcS;
  r.customSigned.zaunPreservedAtCath = r.customSigned.cath?.content?.msgContent?.zaun === mcS.zaun;
  // 4. custom type with extra keys
  const mcX = { type: "zaun.ev", text: "fallback extra", zaun: b64url(randomBytes(16)), extra: { n: 1, arr: [1, "x"] }, a_key_first: true };
  r.customExtra = await channelSend(`json ${j([{ msgContent: mcX }])}`, ["cath"], "channel custom extra:");
  r.customExtra.sent = mcX;

  // 5. edit the (unsigned) custom message
  const mcEdit = { type: "zaun.ev", text: "fallback channel (edited)", zaun: b64url(randomBytes(48)) };
  const me = { cath: C.cath.mark(), relay: C.relay.mark() };
  const upd = await C.alice.cmd(`/_update item #${state.aliceGid} ${state.customItemId} json ${j({ msgContent: mcEdit, mentions: {} })}`);
  r.edit = { sent: mcEdit, responseType: upd?.type, error: upd?.type !== "chatItemUpdated" ? upd : undefined };
  for (const n of ["cath", "relay"]) {
    const ev = await C[n].waitFor((e) => e?.type === "chatItemUpdated", { since: me[n], timeoutMs: 20000 });
    r.edit[n] = ev ? summariseItem(ev.chatItem?.chatItem) : "NO chatItemUpdated within 20s";
    r.edit[`${n}Events`] = eventTypes(C[n], me[n]);
  }
  say("channel edit:", j(r.edit).slice(0, 1500));

  // 6. a second custom message that will be deleted
  const mcDel = { type: "zaun.ev", text: "to be deleted", zaun: b64url(randomBytes(24)) };
  r.toDelete = await channelSend(`json ${j([{ msgContent: mcDel }])}`, ["cath", "relay"], "channel custom (to delete):");
  const md = { cath: C.cath.mark(), relay: C.relay.mark() };
  const del = await C.alice.cmd(`/_delete item #${state.aliceGid} ${r.toDelete.senderItem?.itemId} broadcast`);
  r.delete = { responseType: del?.type, error: del?.type !== "chatItemsDeleted" ? del : undefined };
  for (const n of ["cath", "relay"]) {
    const ev = await C[n].waitFor((e) => e?.type === "chatItemsDeleted", { since: md[n], timeoutMs: 20000 });
    r.delete[n] = ev ? ev.chatItemDeletions?.map((d) => ({ deleted: summariseItem(d.deletedChatItem?.chatItem), toItem: summariseItem(d.toChatItem?.chatItem) })) : "NO chatItemsDeleted within 20s";
    r.delete[`${n}Events`] = eventTypes(C[n], md[n]);
  }
  say("channel delete:", j(r.delete).slice(0, 1500));
  await sleep(2000);

  // 7. dan joins after all that: what does the relay's history give him?
  const mdan = C.dan.mark();
  r.danJoin = await joinChannel("dan");
  state.gid.dan = r.danJoin.groupId;
  await sleep(8000);
  r.danEvents = eventTypes(C.dan, mdan);
  r.danReceivedItems = C.dan.events.slice(mdan).flatMap((e) => newItems(e)).filter(([ci]) => isGroupItemFor(state.gid.dan)(ci)).map(([, it]) => summariseItem(it));
  const danChat = await C.dan.cmd(`/_get chat #${state.gid.dan} count=200`);
  r.danStoredItems = danChat?.chat?.chatItems?.map(summariseItem);
  say("dan history:", r.danReceivedItems.length, "received items;", (r.danStoredItems ?? []).length, "stored items");

  // 8. can a subscriber (observer) post into the channel?
  const mo = { alice: C.alice.mark(), relay: C.relay.mark(), dan: C.dan.mark() };
  const obs = await C.cath.cmd(`/_send #${state.gid.cath} text observer post attempt`);
  r.observerPost = { responseType: obs?.type, response: obs?.type === "newChatItems" ? summariseItem(obs.chatItems?.[0]?.chatItem) : obs };
  for (const n of ["alice", "relay", "dan"]) {
    const ev = await C[n].waitFor((e) => newItems(e).some(([, it]) => it?.meta?.itemText === "observer post attempt"), { since: mo[n], timeoutMs: 8000 });
    r.observerPost[`receivedBy_${n}`] = !!ev;
  }
  say("observer post:", j(r.observerPost).slice(0, 600));

  // what cath and the relay have stored
  for (const n of ["cath", "relay", "alice"]) {
    const ch = await C[n].cmd(`/_get chat #${state.gid[n]} count=50`);
    r[`${n}StoredItems`] = ch?.chat?.chatItems?.map(summariseItem);
  }
  results.steps.channel = r;
}

// ---------------------------------------------------------------------------------------
function findPq(obj, path = "", out = {}) {
  if (obj && typeof obj === "object") {
    for (const [k, v] of Object.entries(obj)) {
      const p = path ? `${path}.${k}` : k;
      if (/pq/i.test(k)) out[p] = v;
      else findPq(v, p, out);
    }
  }
  return out;
}

async function stepPq() {
  const r = {};
  if (state.aliceBobId) {
    r.aliceContactBob = findPq(await C.alice.cmd(`/_info @${state.aliceBobId}`));
    r.bobContactAlice = findPq(await C.bob.cmd(`/_info @${state.bobAliceId}`));
  }
  for (const n of ["alice", "relay", "cath", "dan"]) {
    if (!state.gid?.[n]) continue;
    const mem = await C[n].cmd(`/_members #${state.gid[n]}`);
    const members = mem?.group?.members ?? mem?.members ?? [];
    r[`${n}Members`] = [];
    for (const m of members) {
      const info = await C[n].cmd(`/_info #${state.gid[n]} ${m.groupMemberId}`);
      r[`${n}Members`].push({ member: m.localDisplayName, role: m.memberRole, isRelay: m.memberRole === "relay" || undefined, pq: findPq(info) });
    }
    if (!members.length) r[`${n}MembersRaw`] = mem;
  }
  // relay's contact-address connection with the owner, if any
  results.steps.pq = r;
  say("pq:", j(r).slice(0, 3000));
}

// ---------------------------------------------------------------------------------------
// Sizes: random base64url strings (what a Zaun payload is), so compression can only gain
// the ~25% that base64's 6-bit alphabet allows. A few sizes, one message at a time.
const randB64 = (n) => b64url(randomBytes(Math.ceil((n * 3) / 4) + 3)).slice(0, n);
const SIZES = (process.env.SIZES ?? "4000,8000,12000,14000,15000,15350,15400,15450,15500,16000,20000").split(",").map(Number);

async function trySize(kind, where, n) {
  const tag = `${kind}-${where}-${n}`;
  let msgContent;
  if (kind === "text") msgContent = { type: "text", text: `${tag}:${randB64(n)}` };
  else msgContent = { type: "zaun.ev", text: tag, zaun: randB64(n) };
  const body = j([{ msgContent }]);
  const [sendRef, receivers] = where === "direct"
    ? [`@${state.aliceBobId}`, ["bob"]]
    : [`#${state.aliceGid}(as_group=on)${kind === "zaunSigned" ? " sign=on" : ""}`, ["cath", "relay"]];
  const marks = Object.fromEntries([...receivers, "alice"].map((x) => [x, C[x].mark()]));
  const sent = await C.alice.cmd(`/_send ${sendRef} json ${body}`);
  const out = { kind, where, chars: n, jsonBytes: Buffer.byteLength(j(msgContent)), sendResponse: sent?.type };
  if (sent?.type !== "newChatItems") out.sendError = sent?.chatError ?? sent;
  for (const x of receivers) {
    const ev = await C[x].waitFor((e) => newItems(e).some(([, it]) => (it?.meta?.itemText ?? "").startsWith(tag)), { since: marks[x], timeoutMs: sent?.type === "newChatItems" ? 15000 : 1000 });
    if (ev) {
      const it = newItems(ev).find(([, it]) => (it?.meta?.itemText ?? "").startsWith(tag))[1];
      const mc = it?.content?.msgContent;
      out[x] = kind === "text" ? (mc?.text === msgContent.text ? "received intact" : "received ALTERED") : (mc?.zaun === msgContent.zaun ? "received intact" : "received ALTERED");
    } else out[x] = "not received";
  }
  // the sender's own view of the item status after the wait
  if (sent?.type === "newChatItems") {
    const chatRef = where === "direct" ? `@${state.aliceBobId}` : `#${state.aliceGid}`;
    const ch = await C.alice.cmd(`/_get chat ${chatRef} count=5`);
    const it = ch?.chat?.chatItems?.find((it) => (it?.meta?.itemText ?? "").startsWith(tag));
    out.senderItemStatus = it?.meta?.itemStatus;
  }
  // any error events around this send (sender side and relay side)
  const errs = (c, since) => c.events.slice(since).filter((e) => /error/i.test(e?.type ?? "")).map((e) => j(e).slice(0, 400));
  out.aliceErrorEvents = errs(C.alice, marks.alice);
  if (marks.relay !== undefined) out.relayErrorEvents = errs(C.relay, marks.relay);
  say("size", j(out).slice(0, 700));
  return out;
}

async function stepSizes() {
  const r = [];
  for (const where of ["direct", "channel"]) {
    if (where === "direct" && !state.aliceBobId) continue;
    if (where === "channel" && !state.aliceGid) continue;
    for (const kind of where === "channel" ? ["text", "zaun", "zaunSigned"] : ["text", "zaun"]) {
      for (const n of SIZES) {
        const o = await trySize(kind, where, n);
        r.push(o);
        await sleep(300);
      }
    }
  }
  results.steps.sizes = r;
}

// ---------------------------------------------------------------------------------------
// History on join: send HISTORY_N (default 105) short items, then eve joins.
async function stepHistory() {
  const N = Number(process.env.HISTORY_N ?? 105);
  const r = { sentCount: N };
  const mr = C.relay.mark();
  const mc = C.cath.mark();
  for (let i = 1; i <= N; i += 15) {
    const batch = [];
    for (let k = i; k < Math.min(i + 15, N + 1); k++) {
      batch.push(k % 2 ? { msgContent: { type: "text", text: `hist ${k}` } } : { msgContent: { type: "zaun.ev", text: `hist ${k}`, zaun: randB64(40) } });
    }
    const s = await C.alice.cmd(`/_send #${state.aliceGid}(as_group=on) json ${j(batch)}`);
    if (s?.type !== "newChatItems") { r.sendError = s; break; }
    await sleep(500);
  }
  // wait until the relay has the last one
  const last = await C.relay.waitFor((e) => newItems(e).some(([, it]) => it?.meta?.itemText === `hist ${N}`), { since: mr, timeoutMs: 60000 });
  r.relayGotLast = !!last;
  await C.cath.waitFor((e) => newItems(e).some(([, it]) => it?.meta?.itemText === `hist ${N}`), { since: mc, timeoutMs: 60000 });
  // live delivery to an existing subscriber: order and duplicates
  const seqOf = (c, since) => c.events.slice(since).flatMap(newItems).map(([, it]) => it?.meta?.itemText ?? "").filter((t) => t.startsWith("hist ")).map((t) => Number(t.slice(5)));
  const cathSeq = seqOf(C.cath, mc);
  r.cathLive = { received: cathSeq.length, unique: new Set(cathSeq).size, inOrder: cathSeq.every((v, i) => i === 0 || v > cathSeq[i - 1]) };
  await sleep(2000);
  const me = C.eve.mark();
  r.eveJoin = await joinChannel("eve");
  state.gid.eve = r.eveJoin.groupId;
  // wait for the history to settle
  let prev = -1;
  for (let k = 0; k < 20; k++) {
    await sleep(1500);
    const n = C.eve.events.slice(me).flatMap(newItems).length;
    if (n === prev) break;
    prev = n;
  }
  const items = C.eve.events.slice(me).flatMap(newItems).filter(([, it]) => it?.chatDir?.type === "channelRcv" && it?.content?.type === "rcvMsgContent").map(([, it]) => it.meta.itemText);
  r.eveContentItemsReceived = items.length;
  r.eveFirst = items.slice(0, 3).map((t) => t.slice(0, 40));
  r.eveLast = items.slice(-3).map((t) => t.slice(0, 40));
  const histItems = items.filter((t) => t.startsWith("hist "));
  r.eveHistItems = histItems.length;
  const eveSeq = histItems.map((t) => Number(t.slice(5)));
  r.eveHistUnique = new Set(eveSeq).size;
  r.eveHistInOrder = eveSeq.every((v, i) => i === 0 || v > eveSeq[i - 1]);
  r.eveHistRange = histItems.length ? [histItems[0], histItems[histItems.length - 1]] : null;
  r.eveEventTypes = [...new Set(C.eve.events.slice(me).map((e) => e?.type))];
  r.eveErrorEvents = C.eve.events.slice(me).filter((e) => /error/i.test(e?.type ?? "")).map((e) => j(e).slice(0, 400));
  results.steps.history = r;
  say("history:", j(r));
}

// ---------------------------------------------------------------------------------------
const handlers = { servers: stepServers, direct: stepDirect, channel: stepChannel, pq: stepPq, sizes: stepSizes, history: stepHistory };
for (const s of ["servers", ...steps.filter((s) => s !== "servers")]) {
  if (!handlers[s]) { say("skip unknown/unimplemented step", s); continue; }
  say("=== step", s);
  try {
    await handlers[s]();
  } catch (e) {
    say("step", s, "FAILED:", e.stack ?? e);
    results.steps[s] = { ...(results.steps[s] ?? {}), error: String(e.stack ?? e) };
  }
  save();
}
results.finished = new Date().toISOString();
save();
for (const c of Object.values(C)) c.close();
say("done");
process.exit(0);
