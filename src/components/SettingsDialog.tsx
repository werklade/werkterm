import { IconSetEditor } from "./IconSetEditor";
import { errorText } from "../lib/backendError";
import { DesignEditor } from "./DesignEditor";
import { TUX_PERFORMANCE, tuxTestEvent } from "./TuxOverlay";
import { useVirtualMachine } from "../lib/virtualMachine";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import { buildFontFamily, fontFamilyMatches, fontKey, fontsChangedEvent, groupImportedFonts, importedFontsSnapshot, isDefaultFontFamily, loadImportedFonts, registerImportedFont, unregisterImportedFont, visibleSystemFonts, type ImportedFont, type SystemFont } from "../lib/fonts";
import { defaultLogFolder } from "../lib/sessionLog";
import { useModal } from "./useModal";
import { describeRemembered, hasRemembered, resetRemembered } from "../lib/paste";
import { defaultSettings, normalizeSettings, selectedTheme, uiScales, type Settings } from "../lib/settings";
import { ansiKeys, importedThemeId, terminalThemes, themeLabel, type TerminalTheme } from "../lib/terminalThemes";
import { dataDirStatus, type DataDirStatus } from "../lib/dataDir";
import { DataDirSection } from "./DataDirForm";
import { channelNotes, updateStartNote, type UpdateInfo } from "../lib/updateState";
import { updateInfo } from "../lib/update";
import { nextTabIndex } from "../lib/tabKeys";
import { formatLineTime, maxLineTimePatternLength } from "../lib/lineTimes";
import { t, useLanguage, type LanguageSetting, type TextKey } from "../i18n";
type SettingsTab = "general" | "terminal" | "editor" | "log" | "design" | "updates" | "dataDir";
const lineTimePresets = ["HH:mm:ss", "HH:mm", "h:mm:ss tt", "dd.MM. HH:mm:ss", "dd.MM.yyyy HH:mm", "ddd HH:mm:ss"];
const tabs: { id: SettingsTab; label: TextKey }[] = [
  { id: "general", label: "settings.tab.general" }, { id: "terminal", label: "settings.tab.terminal" }, { id: "editor", label: "settings.tab.editor" },
  { id: "log", label: "settings.tab.log" }, { id: "design", label: "settings.tab.design" }, { id: "updates", label: "settings.tab.updates" }, { id: "dataDir", label: "settings.tab.dataDir" },
];
function NumberSetting({ label, value, min, max, step, disabled, onValue }: { label: string; value: number; min: number; max: number; step: number; disabled?: boolean; onValue(value: number): void }) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  return <label>{label}<input type="number" disabled={disabled} min={min} max={max} step={step} value={draft} onChange={e => {
    const text = e.target.value; setDraft(text);
    const next = Number(text);
    if (text !== "" && Number.isFinite(next) && next >= min && next <= max) onValue(next);
  }} onBlur={() => {
    const parsed = Number(draft);
    const next = draft !== "" && Number.isFinite(parsed) ? Math.max(min, Math.min(max, parsed)) : value;
    setDraft(String(next));
    // Only a real change is saved: the shown value can be a limit of the current mode instead of the stored one.
    if (next !== value) onValue(next);
  }} /></label>;
}
export function SettingsDialog({ settings, onChange, onClose, onClearRecents, tabPasteCount = 0, onResetTabPaste, onChangeDataDir, onDefaultDataDir }: { settings: Settings; onChange(settings: Settings): void; onClose(): void; onClearRecents(): void; tabPasteCount?: number; onResetTabPaste?(): void; onChangeDataDir?(status: DataDirStatus): void; onDefaultDataDir?(status: DataDirStatus): void }) {
  const dialog = useModal();
  const language = useLanguage();
  const virtualMachine = useVirtualMachine();
  const [tab, setTab] = useState<SettingsTab>("general");
  // Local (no network): install kind for the .deb hint and whether WERKTERM_UPDATE_CHANNEL overrides the setting.
  const [channelInfo, setChannelInfo] = useState<UpdateInfo | null>(null);
  useEffect(() => {
    if (tab !== "updates") return;
    let current = true;
    void updateInfo(settings.updateChannel).then(info => { if (current) setChannelInfo(info); }).catch(() => { if (current) setChannelInfo(null); });
    return () => { current = false; };
  }, [tab, settings.updateChannel]);
  const [error, setError] = useState("");
  const [dataDir, setDataDir] = useState<DataDirStatus | null>(null);
  const [dataDirError, setDataDirError] = useState("");
  useEffect(() => { void dataDirStatus().then(setDataDir).catch(reason => setDataDirError(errorText(reason))); }, []);
  const [lineTimeDraft, setLineTimeDraft] = useState<string | null>(null);
  const customLineTime = lineTimeDraft !== null || !lineTimePresets.includes(settings.lineTimeFormat);
  const previewTime = new Date();
  const [busy, setBusy] = useState(false);
  const current = useRef(settings); current.current = settings;
  const change = (patch: Partial<Settings>) => onChange(normalizeSettings({ ...current.current, ...patch }));
  const number = (label: string, key: "fontSize" | "lineHeight" | "scrollback" | "editorFontSize" | "tuxIdleMinutes" | "tuxCount", min: number, max: number, step = 1) => <NumberSetting key={key} label={label} value={Math.min(settings[key], max)} min={min} max={max} step={step} disabled={!settings.tuxEnabled && (key === "tuxIdleMinutes" || key === "tuxCount")} onValue={value => change({ [key]: value })} />;
  const check = (label: string, key: "tuxEnabled" | "tuxInVm" | "copyOnSelect" | "cursorBlink" | "promptHighlight" | "localHostTitle" | "sessionHostTitle" | "lineTimestamps" | "editorWrap" | "confirmRemoteSave" | "confirmCloseSsh" | "logAllSessions" | "logStripAnsi") => <label className="settings-check"><input type="checkbox" checked={settings[key]} disabled={key === "tuxInVm" && !settings.tuxEnabled} onChange={e => change({ [key]: e.target.checked })} />{label}</label>;
  const importColors = async () => {
    setBusy(true); setError("");
    try {
      let imported: TerminalTheme;
      try { imported = await invoke<TerminalTheme>("import_mobaxterm_colors", { path: null }); }
      catch {
        const path = await open({ title: t("settings.importColors.title"), filters: [{ name: "MobaXterm.ini", extensions: ["ini"] }], multiple: false, directory: false });
        if (typeof path !== "string") return;
        imported = await invoke<TerminalTheme>("import_mobaxterm_colors", { path });
      }
      change({ importedTheme: imported, theme: importedThemeId });
    } catch (reason) { setError(errorText(reason)); } finally { setBusy(false); }
  };
  // Font lists: loaded once per opening, only while the terminal tab is shown for the first time.
  // Imported fonts come first; the slower system list fills its group when it arrives.
  const [systemFonts, setSystemFonts] = useState<SystemFont[] | null>(null);
  const [importedFonts, setImportedFonts] = useState<ImportedFont[]>(importedFontsSnapshot);
  const [showAllFonts, setShowAllFonts] = useState(false);
  const fontsRequested = useRef(false);
  useEffect(() => {
    if (tab !== "terminal" || fontsRequested.current) return;
    fontsRequested.current = true;
    void loadImportedFonts().then(setImportedFonts).catch(reason => setError(errorText(reason)));
    void invoke<SystemFont[]>("fonts_list_system").then(setSystemFonts).catch(reason => { setError(errorText(reason)); setSystemFonts([]); });
  }, [tab]);
  // Follows registrations and removals from elsewhere (other instance, data folder reload).
  useEffect(() => {
    const changed = () => setImportedFonts(importedFontsSnapshot());
    window.addEventListener(fontsChangedEvent, changed);
    return () => window.removeEventListener(fontsChangedEvent, changed);
  }, []);
  const importedFamilies = groupImportedFonts(importedFonts);
  const importedKeys = new Set(importedFamilies.map(family => family.key));
  const selectedImported = importedFamilies.find(family => fontFamilyMatches(settings.fontFamily, family.family));
  const selectedSystem = selectedImported ? undefined : systemFonts?.find(font => fontFamilyMatches(settings.fontFamily, font.family));
  const fontChoice = isDefaultFontFamily(settings.fontFamily) ? "default" : selectedImported ? `imp:${selectedImported.key}` : selectedSystem ? `sys:${selectedSystem.family}` : "custom";
  const shownImported = importedFamilies.filter(family => showAllFonts || family.monospaced || family.broken || family === selectedImported);
  const shownSystem = visibleSystemFonts(systemFonts ?? [], importedKeys, showAllFonts, selectedSystem && fontKey(selectedSystem.family));
  const chooseFont = (value: string) => {
    if (value === "default") change({ fontFamily: defaultSettings.fontFamily });
    else if (value.startsWith("imp:")) { const family = importedFamilies.find(entry => entry.key === value.slice(4)); if (family) change({ fontFamily: buildFontFamily(family.family) }); }
    else if (value.startsWith("sys:")) change({ fontFamily: buildFontFamily(value.slice(4)) });
  };
  const importFont = async () => {
    setBusy(true); setError("");
    try {
      const path = await open({ title: t("settings.font.import.title"), filters: [{ name: t("settings.font.import.filter"), extensions: ["ttf", "otf"] }], multiple: false, directory: false });
      if (typeof path !== "string") return;
      const font = await invoke<ImportedFont>("fonts_import", { path });
      try { await registerImportedFont(font); }
      catch (reason) {
        // The browser rejected the face: do not leave an unusable file behind.
        console.warn(`font ${font.id} not usable`, reason);
        await invoke<void>("fonts_delete", { id: font.id }).catch(() => undefined);
        setError(t("settings.font.loadFailed"));
        return;
      }
      setImportedFonts(await loadImportedFonts());
      window.dispatchEvent(new Event(fontsChangedEvent));
      change({ fontFamily: buildFontFamily(font.family) });
    } catch (reason) { setError(errorText(reason)); } finally { setBusy(false); }
  };
  const removeFont = async () => {
    const family = selectedImported;
    if (!family) return;
    setBusy(true); setError("");
    try {
      if (!await confirm(t("settings.font.remove.confirm", { name: family.family }), { title: t("settings.font.remove.title"), kind: "warning" })) return;
      // Every face (weight/style) of the family; a failure stops with the remaining faces still listed.
      try { for (const id of family.ids) { await invoke<void>("fonts_delete", { id }); unregisterImportedFont(id); } }
      finally { setImportedFonts(importedFontsSnapshot()); }
      change({ fontFamily: defaultSettings.fontFamily });
    } catch (reason) { setError(errorText(reason)); } finally { setBusy(false); }
  };
  useEffect(() => { if (!current.current.logFolder) void defaultLogFolder().then(logFolder => { if (!current.current.logFolder) change({ logFolder }); }).catch(reason => setError(errorText(reason))); }, []);
  const theme = selectedTheme(settings);
  return <dialog ref={dialog} className="ssh-dialog settings-dialog" aria-label={t("menu.settings")} onCancel={e => { e.preventDefault(); onClose(); }}>
    <h2>{t("menu.settings")}</h2><div className="settings-body"><div role="tablist" aria-orientation="vertical" aria-label={t("settings.tabs.label")}>{tabs.map((entry, index) => <button id={`settings-tab-${entry.id}`} role="tab" aria-selected={tab === entry.id} aria-controls="settings-panel" tabIndex={tab === entry.id ? 0 : -1} key={entry.id} onKeyDown={e => { const target = nextTabIndex(e.key, index, tabs.length); if (target !== null) { e.preventDefault(); const next = tabs[target].id; setTab(next); document.getElementById(`settings-tab-${next}`)?.focus(); } }} onClick={() => setTab(entry.id)}>{t(entry.label)}</button>)}</div>
    <div id="settings-panel" role="tabpanel" aria-labelledby={`settings-tab-${tab}`} className="settings-fields">{tab === "general" ? <>
      <label>{t("settings.language")}<select value={settings.language} onChange={e => change({ language: e.target.value as LanguageSetting })}><option value="system">{t("settings.language.system")}</option><option value="de">{t("settings.language.de")}</option><option value="en">{t("settings.language.en")}</option></select></label>
      <label>{t("settings.uiScale")}<select value={settings.uiScale} onChange={e => change({ uiScale: Number(e.target.value) as Settings["uiScale"] })}>{uiScales.map(scale => <option key={scale} value={scale}>{t("settings.uiScale.value", { percent: scale })}</option>)}</select></label>
      <label>{t("settings.toolOpening")}<select aria-describedby="settings-tool-opening-hint" value={settings.toolOpening}
        onChange={event => change({ toolOpening: event.target.value === "window" ? "window" : "tab" })}>
        <option value="tab">{t("settings.toolOpening.tab")}</option>
        <option value="window">{t("settings.toolOpening.window")}</option>
      </select></label>
      <p id="settings-tool-opening-hint">{t("settings.toolOpening.hint")}</p>
      <label>{t("settings.cert.folder")}<input value={settings.certStoreFolder} spellCheck={false} onChange={e => change({ certStoreFolder: e.target.value })} onBlur={e => change({ certStoreFolder: e.target.value.trim() })} /></label>
      <button type="button" onClick={() => { void open({ directory: true, multiple: false, title: t("settings.cert.chooseTitle") }).then(path => { if (typeof path === "string") change({ certStoreFolder: path }); }).catch(reason => setError(errorText(reason))); }}>{t("settings.cert.choose")}</button>
      <div className="settings-action-row"><button type="button" className="settings-secondary" onClick={onClearRecents}>{t("settings.clearRecents")}</button></div>
    </> : tab === "terminal" ? <>
      <h3>{t("settings.tux.heading")}</h3>{check(t("settings.tux.enable"), "tuxEnabled")}{virtualMachine && <><p>{t("settings.tux.vm.note")}</p>{check(t("settings.tux.vm.start"), "tuxInVm")}</>}{number(t("settings.tux.idle"), "tuxIdleMinutes", 1, 120)}{number(t("settings.tux.count"), "tuxCount", 1, TUX_PERFORMANCE[settings.tuxPerformance].maxTuxes)}<p>{t("settings.tux.count.note")}</p><label>{t("settings.tux.speed")}<select disabled={!settings.tuxEnabled} value={settings.tuxSpeed} onChange={e => change({ tuxSpeed: e.target.value as Settings["tuxSpeed"] })}><option value="slow">{t("settings.tux.speed.slow")}</option><option value="normal">{t("settings.tux.speed.normal")}</option><option value="fast">{t("settings.tux.speed.fast")}</option><option value="faster">{t("settings.tux.speed.faster")}</option></select></label><label>{t("settings.tux.fall")}<select disabled={!settings.tuxEnabled} value={settings.tuxFall} onChange={e => change({ tuxFall: e.target.value as Settings["tuxFall"] })}><option value="slow">{t("settings.tux.fall.slow")}</option><option value="normal">{t("settings.tux.fall.normal")}</option><option value="fast">{t("settings.tux.fall.fast")}</option></select></label><label>{t("settings.tux.dig")}<select disabled={!settings.tuxEnabled} value={settings.tuxDig} onChange={e => change({ tuxDig: e.target.value as Settings["tuxDig"] })}><option value="off">{t("settings.tux.dig.off")}</option><option value="low">{t("settings.tux.dig.low")}</option><option value="normal">{t("settings.tux.dig.normal")}</option><option value="high">{t("settings.tux.dig.high")}</option></select></label><label>{t("settings.tux.performance")}<select disabled={!settings.tuxEnabled} aria-describedby="tux-performance-note" value={settings.tuxPerformance} onChange={e => change({ tuxPerformance: e.target.value === "low" ? "low" : "normal" })}><option value="normal">{t("settings.tux.performance.normal")}</option><option value="low">{t("settings.tux.performance.low")}</option></select></label><p id="tux-performance-note">{t("settings.tux.performance.note")}</p><button onClick={() => { onClose(); setTimeout(() => window.dispatchEvent(new Event(tuxTestEvent)), 100); }}>{t("settings.tux.test")}</button>
      <label>{t("settings.pasteConfirm")}<select value={settings.pasteConfirm} onChange={e => change({ pasteConfirm: e.target.value as Settings["pasteConfirm"] })}><option value="multiline">{t("settings.pasteConfirm.multiline")}</option><option value="always">{t("settings.pasteConfirm.always")}</option><option value="never">{t("settings.pasteConfirm.never")}</option></select></label>
      <div className="settings-remembered"><span role="status">{describeRemembered(settings.pasteRemember, tabPasteCount)}</span><button type="button" disabled={!hasRemembered(settings.pasteRemember, tabPasteCount)} onClick={() => { change({ pasteRemember: resetRemembered() }); onResetTabPaste?.(); }}>{t("settings.pasteReset")}</button></div>
      <label>{t("settings.fontFamily")}<select value={fontChoice} disabled={busy} onChange={e => chooseFont(e.target.value)}>
        {fontChoice === "custom" && <option value="custom">{t("settings.font.custom", { value: settings.fontFamily })}</option>}
        <optgroup label={t("settings.font.group.default")}><option value="default">{t("settings.font.default")}</option></optgroup>
        {shownImported.length > 0 && <optgroup label={t("settings.font.group.imported")}>{shownImported.map(family => <option key={family.key} value={`imp:${family.key}`}>{family.broken ? t("settings.font.broken", { name: family.family }) : family.family}</option>)}</optgroup>}
        {systemFonts === null ? <optgroup label={t("settings.font.group.system")}><option value="loading" disabled>{t("settings.font.loading")}</option></optgroup>
          : shownSystem.length > 0 && <optgroup label={t("settings.font.group.system")}>{shownSystem.map(font => <option key={font.family} value={`sys:${font.family}`}>{font.family}</option>)}</optgroup>}
      </select></label>
      <label className="settings-check"><input type="checkbox" checked={showAllFonts} onChange={e => setShowAllFonts(e.target.checked)} />{t("settings.font.showAll")}</label>
      <div className="settings-remembered"><button type="button" disabled={busy} onClick={() => void importFont()}>{t("settings.font.import")}</button><button type="button" disabled={busy || !selectedImported} onClick={() => void removeFont()}>{t("settings.font.remove")}</button></div>
      <p className="settings-font-preview" aria-label={t("settings.font.preview")} style={{ fontFamily: settings.fontFamily }}>AaBb 0Oo 1lI {"{}[] => ->"}</p>
      {number(t("settings.fontSize"), "fontSize", 8, 32)}{number(t("settings.lineHeight"), "lineHeight", 1, 2, .1)}
      <label>{t("settings.cursorStyle")}<select value={settings.cursorStyle} onChange={e => change({ cursorStyle: e.target.value as Settings["cursorStyle"] })}><option value="block">{t("settings.cursorStyle.block")}</option><option value="bar">{t("settings.cursorStyle.bar")}</option><option value="underline">{t("settings.cursorStyle.underline")}</option></select></label>
      {check(t("settings.confirmCloseSsh"), "confirmCloseSsh")}
      {check(t("settings.copyOnSelect"), "copyOnSelect")}<label>{t("settings.rightClick")}<select value={settings.rightClick} onChange={e => change({ rightClick: e.target.value as "menu" | "paste" })}><option value="menu">{t("settings.rightClick.menu")}</option><option value="paste">{t("settings.rightClick.paste")}</option></select></label>
      {check(t("settings.cursorBlink"), "cursorBlink")}{number(t("settings.scrollback"), "scrollback", 1000, 100000)}
      {check(t("settings.promptHighlight"), "promptHighlight")}{check(t("settings.lineTimestamps"), "lineTimestamps")}
      <label>{t("settings.lineTimeFormat")}<select disabled={!settings.lineTimestamps} value={customLineTime ? "" : settings.lineTimeFormat} onChange={e => {
        const pattern = e.target.value;
        setLineTimeDraft(pattern === "" ? settings.lineTimeFormat : null);
        if (pattern !== "") change({ lineTimeFormat: pattern });
      }}>{lineTimePresets.map(pattern => <option key={pattern} value={pattern}>{formatLineTime(previewTime, pattern, language)}</option>)}<option value="">{t("settings.lineTimeFormat.custom")}</option></select></label>
      {customLineTime && <><input type="text" aria-label={t("settings.lineTimeFormat.input")} aria-describedby="line-time-format-hint" disabled={!settings.lineTimestamps} maxLength={maxLineTimePatternLength} value={lineTimeDraft ?? settings.lineTimeFormat} onChange={e => {
        setLineTimeDraft(e.target.value);
        change({ lineTimeFormat: e.target.value });
      }} onBlur={() => setLineTimeDraft(null)} /><p>{t("settings.lineTimeFormat.preview", { time: formatLineTime(previewTime, settings.lineTimeFormat, language) })}</p><p id="line-time-format-hint">{t("settings.lineTimeFormat.hint")}</p></>}
      {check(t("settings.localHostTitle"), "localHostTitle")}{check(t("settings.sessionHostTitle"), "sessionHostTitle")}
      <label>{t("settings.colorScheme")}<select value={settings.theme} onChange={e => change({ theme: e.target.value })}><option value="design">{t("settings.colorScheme.design")}</option>{[...Object.keys(terminalThemes), ...(settings.importedTheme ? [importedThemeId] : [])].map(name => <option key={name} value={name}>{themeLabel(name)}</option>)}</select></label>
      <div className="theme-preview" style={{ background: theme.background, color: theme.foreground }}><p>{t("settings.preview")}</p><div>{ansiKeys.map(key => <span key={key} title={`${key}: ${theme[key]}`} style={{ background: theme[key] }} />)}</div></div>
      <button disabled={busy} onClick={() => void importColors()}>{t("settings.importColors")}</button>
    </> : tab === "log" ? <><label>{t("settings.log.folder")}<input value={settings.logFolder} onChange={e => change({ logFolder: e.target.value })} /></label><button onClick={() => { void open({ directory: true, multiple: false, title: t("settings.log.chooseTitle") }).then(path => { if (typeof path === "string") change({ logFolder: path }); }).catch(reason => setError(errorText(reason))); }}>{t("settings.log.choose")}</button>{check(t("settings.log.all"), "logAllSessions")}{check(t("settings.log.strip"), "logStripAnsi")}<p>{t("settings.log.note")}</p></> : tab === "updates" ? <><label className="settings-check"><input type="checkbox" aria-describedby="update-start-note" checked={settings.updateCheckOnStart} onChange={e => change({ updateCheckOnStart: e.target.checked })} />{t("settings.updates.onStart")}</label><p id="update-start-note">{updateStartNote()}</p><label>{t("settings.updates.channel")}<select aria-describedby="update-channel-note" value={settings.updateChannel} onChange={e => change({ updateChannel: e.target.value === "test" ? "test" : "stable" })}><option value="stable">{t("settings.updates.channel.stable")}</option><option value="test">{t("settings.updates.channel.test")}</option></select></label><p id="update-channel-note">{t("settings.updates.channel.note")}</p>{channelNotes(channelInfo).map(note => <p key={note}>{note}</p>)}</> : tab === "dataDir" ? <DataDirSection status={dataDir} error={dataDirError} onChange={() => { if (dataDir) onChangeDataDir?.(dataDir); }} onDefault={() => { if (dataDir) onDefaultDataDir?.(dataDir); }} /> : tab === "design" ? null : <>{number(t("settings.fontSize"), "editorFontSize", 8, 32)}{check(t("settings.editor.wrap"), "editorWrap")}{check(t("settings.editor.confirmRemoteSave"), "confirmRemoteSave")}<label>{t("settings.editor.tabSize")}<select value={settings.editorTabSize} onChange={e => change({ editorTabSize: Number(e.target.value) as 2 | 4 | 8 })}>{[2, 4, 8].map(n => <option key={n}>{n}</option>)}</select></label></>}<div hidden={tab !== "design"}><DesignEditor name={settings.design} onChange={design => change({ design })} /><IconSetEditor value={settings.iconSet} onChange={iconSet => change({ iconSet })} /></div></div></div>
    <div className="settings-footer">{error && <p role="alert">{error}</p>}<p>{t("settings.autoApply")}</p><div className="dialog-actions"><button hidden={tab === "general" || tab === "design" || tab === "dataDir" || tab === "updates"} onClick={() => { setLineTimeDraft(null); change(tab === "terminal" ? { tuxEnabled: true, tuxIdleMinutes: 10, tuxCount: 4, tuxSpeed: defaultSettings.tuxSpeed, tuxFall: defaultSettings.tuxFall, tuxDig: defaultSettings.tuxDig, tuxPerformance: "normal", tuxInVm: false, copyOnSelect: true, rightClick: "menu", pasteConfirm: defaultSettings.pasteConfirm, fontFamily: defaultSettings.fontFamily, fontSize: 14, lineHeight: 1, cursorStyle: "block", cursorBlink: true, scrollback: 1000, promptHighlight: true, localHostTitle: defaultSettings.localHostTitle, sessionHostTitle: defaultSettings.sessionHostTitle, lineTimestamps: false, lineTimeFormat: defaultSettings.lineTimeFormat, theme: defaultSettings.theme } : tab === "log" ? { logFolder: "", logAllSessions: false, logStripAnsi: true } : { editorFontSize: 14, editorWrap: false, editorTabSize: 4, confirmRemoteSave: defaultSettings.confirmRemoteSave }); }}>{t("settings.reset")}</button><button autoFocus onClick={onClose}>{t("common.close")}</button></div></div>
  </dialog>;
}
