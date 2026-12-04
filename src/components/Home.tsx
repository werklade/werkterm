import { Fragment, useState } from "react";
import appIcon from "../brand/werkterm-logo.svg";
import { KindIcon } from "./KindIcon";
import { searchSessions, type Recent } from "../lib/history";
import { parseQuickConnect } from "../lib/quickConnect";
import { sessionLabel, jumpHostHint, type SavedSession } from "../lib/sessions";
import { tp, useT } from "../i18n";
export function Home({ sessions, recents, canRestore, restoreLabels, onLocal, onRestore, onSaved, onQuick }: {
  sessions: SavedSession[]; recents: Recent[]; canRestore: boolean; restoreLabels: readonly string[]; onLocal(): void; onRestore(): void;
  onSaved(session: SavedSession): void; onQuick(target: string): void;
}) {
  const t = useT();
  const restoreCount = restoreLabels.length;
  const showRestoreSummary = canRestore && restoreCount > 0;
  const [query, setQuery] = useState(""); const [selected, setSelected] = useState(0);
  const results = searchSessions(sessions, query);
  const quick = parseQuickConnect(query) !== null;
  const count = results.length + Number(quick);
  const choose = (index: number) => { if (results[index]) onSaved(results[index]); else if (quick) onQuick(query.trim()); };
  const visible = recents.filter(r => r.kind === "quick" || sessions.some(s => s.id === r.sessionId)).slice(0, 9);
  return <section className="home" role="tabpanel" id="home-panel" aria-labelledby="tab-home">
    <div className="home-content"><img src={appIcon} alt="" width="86" height="86"/><h1>Werkterm</h1>
    <div className="home-actions"><button onClick={onLocal}>{t("home.startLocal")}</button><button disabled={!canRestore} onClick={onRestore} aria-describedby={showRestoreSummary ? "home-restore-summary" : undefined} title={showRestoreSummary ? restoreLabels.join(", ") : undefined}>{t("home.restore")}</button></div>
    {showRestoreSummary && <p id="home-restore-summary" className="home-restore-summary">{tp("home.restore.summary", restoreCount)} {restoreLabels.slice(0, 3).map((name, i) => <Fragment key={i}>{i > 0 && ", "}<span className="home-restore-name">{name}</span></Fragment>)}{restoreCount > 3 && " " + t("home.restore.more", { count: restoreCount - 3 })}</p>}
    <input className="home-search" aria-label={t("home.search.label")} placeholder={t("home.search.placeholder")} value={query} role="combobox" aria-expanded={count > 0} aria-controls="home-results" aria-activedescendant={count ? `home-result-${Math.min(selected, count - 1)}` : undefined} onChange={e => { setQuery(e.target.value); setSelected(0); }} onKeyDown={e => {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); if (count) setSelected(i => (i + (e.key === "ArrowDown" ? 1 : count - 1)) % count); }
      if (e.key === "Enter" && count) { e.preventDefault(); choose(Math.min(selected, count - 1)); }
      if (e.key === "Escape") setQuery("");
    }}/>
    {count > 0 && <div id="home-results" role="listbox" className="home-results">{results.map((s, i) => <button role="option" aria-selected={i === selected} title={jumpHostHint(s, sessions) || undefined} id={`home-result-${i}`} key={s.id} onClick={() => onSaved(s)}><KindIcon kind={s.kind}/>{s.name} · {sessionLabel(s)}</button>)}{quick && <button role="option" aria-selected={selected === results.length} id={`home-result-${results.length}`} onClick={() => onQuick(query.trim())}>{t("home.quick", { target: query.trim() })}</button>}</div>}
    <h2>{t("home.recent")}</h2>{visible.length ? <div className="recent-grid">{visible.map((r, i) => <button key={i} title={r.kind === "saved" ? (() => { const s = sessions.find(s => s.id === r.sessionId); return s ? jumpHostHint(s, sessions) || undefined : undefined; })() : undefined} onClick={() => { if (r.kind === "quick") onQuick(r.target); else { const s = sessions.find(s => s.id === r.sessionId); if (s) onSaved(s); } }}><KindIcon kind={r.kind === "saved" ? sessions.find(s => s.id === r.sessionId)?.kind ?? "ssh" : parseQuickConnect(r.target)?.kind ?? "ssh"}/>{r.kind === "quick" ? r.target : sessions.find(s => s.id === r.sessionId)?.name}</button>)}</div> : <p>{t("home.recent.empty")}</p>}
    <p className="home-hint">{t("home.hint", { menu: t("menu.help"), item: t("menu.help.shortcuts") })}</p></div>
  </section>;
}
