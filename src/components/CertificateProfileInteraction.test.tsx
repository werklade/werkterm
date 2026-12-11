import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { defaultOverviewView } from "../lib/certProject";
import { archiveStoreFolder, listStore, listStoreArchive, restoreStoreFolder, STORE_CHANGED_EVENT, storeRemoveInfo, type StoreEntry, type SubjectOrg } from "../lib/certs";
import { CertificateRemoveDialog } from "./CertificateRemoveDialog";
import { MoveDialog } from "./CertificateProjects";
import { defaultSettings, type CertOrgProfile } from "../lib/settings";
import { CertificateOverview, OverviewArchive, OverviewResults, OverviewStoreSections, OverviewToolbar } from "./CertificateOverview";
import { CertificateProfileField, type ProfileFieldProps } from "./CertificateProfileField";
import { RequestSection } from "./CertificateRequest";
import { CertificateTool } from "./CertificateTool";

// No DOM: the real components run as plain functions with a minimal hook host (as in NpmWriteFlow.test.tsx),
// and the real JSX handlers are called through the props of the elements they return.
const hooks = vi.hoisted(() => ({ slots: [] as unknown[], index: 0, effects: undefined as Array<() => void | (() => void)> | undefined }));
vi.mock("react", async importOriginal => ({
  ...await importOriginal<typeof import("react")>(),
  useState: (initial: unknown) => {
    const index = hooks.index++;
    const slots = hooks.slots;
    if (!(index in slots)) slots[index] = typeof initial === "function" ? initial() : initial;
    return [slots[index], (next: unknown) => {
      slots[index] = typeof next === "function" ? next(slots[index]) : next;
    }];
  },
  useRef: (initial: unknown) => {
    const index = hooks.index++;
    return hooks.slots[index] ??= { current: initial };
  },
  useEffect: (effect: () => void | (() => void)) => { hooks.effects?.push(effect); },
  useContext: () => null,
  useLayoutEffect: () => undefined,
  useMemo: (compute: () => unknown) => compute(),
  useCallback: (callback: unknown) => callback,
  useId: () => "profile-test",
  useSyncExternalStore: (_subscribe: unknown, snapshot: () => unknown) => snapshot(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));
vi.mock("@tauri-apps/api/path", () => ({ join: vi.fn() }));
vi.mock("../lib/certs", async importOriginal => ({
  ...await importOriginal<typeof import("../lib/certs")>(),
  archiveStoreFolder: vi.fn(), restoreStoreFolder: vi.fn(), storeRemoveInfo: vi.fn(), listStore: vi.fn(), listStoreArchive: vi.fn(),
}));

beforeEach(() => {
  hooks.slots = [];
  // Handlers move the focus with document.getElementById(...)?.focus().
  vi.stubGlobal("document", { getElementById: () => null });
});
afterEach(() => {
  hooks.effects = undefined;
  vi.unstubAllGlobals();
});

type El = ReactElement<Record<string, unknown>>;
function findAll(tree: ReactNode, predicate: (element: El) => boolean): El[] {
  const result: El[] = [];
  for (const child of Children.toArray(tree)) {
    if (!isValidElement<Record<string, unknown>>(child)) continue;
    if (predicate(child)) result.push(child);
    result.push(...findAll(child.props.children as ReactNode, predicate));
  }
  return result;
}
const find = (tree: ReactNode, predicate: (element: El) => boolean): El | undefined => findAll(tree, predicate)[0];
function render<T>(component: () => T): T {
  hooks.index = 0;
  return component();
}
const call = (element: El | undefined, name: string, ...args: unknown[]) => {
  expect(element, `element with ${name}`).toBeDefined();
  (element!.props[name] as (...values: unknown[]) => void)(...args);
};
const button = (tree: ReactNode, label: string) => find(tree, element => element.type === "button" && element.props.children === label);
const withId = (tree: ReactNode, id: string) => find(tree, element => element.props.id === id);
const pick = (value: string) => ({ target: { value } });
const statusText = (tree: ReactNode) => find(tree, element => element.props.role === "status")?.props.children;
const alertText = (tree: ReactNode) => find(tree, element => element.props.role === "alert")?.props.children;
const noop = () => undefined;

const org = (patch: Partial<SubjectOrg> = {}): SubjectOrg => ({ organization: "Muster GmbH", locality: "Berlin", state: "Berlin", country: "DE", ...patch });
const profile = (name: string, patch: Partial<CertOrgProfile> = {}): CertOrgProfile => ({ name, ...org(), ...patch });

describe("profile field: changing the assignment", () => {
  const profiles = [profile("Zeta", { organization: "Zeta Corp" }), profile("Alpha")];
  function field(props: Partial<ProfileFieldProps> = {}) {
    const onAssign = vi.fn();
    const onProfilesChange = vi.fn();
    const current: ProfileFieldProps = { subject: org(), profiles, onProfilesChange, onAssign, ...props };
    return { onAssign, onProfilesChange, view: () => render(() => CertificateProfileField(current)) };
  }
  const open = (f: ReturnType<typeof field>) => { call(button(f.view(), "Ändern"), "onClick"); return () => find(f.view(), element => element.type === "select")!; };

  it("lists automatic, all profiles sorted and no profile", () => {
    const f = field();
    const select = open(f);
    const options = findAll(select(), element => element.type === "option").map(element => element.props.children);
    expect(options).toEqual(["Automatisch (Alpha)", "Alpha", "Zeta", "Kein Profil"]);
    expect(select().props["aria-label"]).toBe("Profil");
    expect(select().props.value).toBe("auto");
  });
  it("names the missing automatic match in the first option", () => {
    const f = field({ subject: org({ organization: "Nobody" }) });
    const options = findAll(open(f)(), element => element.type === "option").map(element => element.props.children);
    expect(options[0]).toBe("Automatisch (kein passendes Profil)");
  });
  it("assigns the chosen profile on Übernehmen and reports it", () => {
    const f = field();
    const select = open(f);
    call(select(), "onChange", pick("profile:Zeta"));
    expect(f.onAssign).not.toHaveBeenCalled();
    call(button(f.view(), "Übernehmen"), "onClick");
    expect(f.onAssign).toHaveBeenCalledExactlyOnceWith("Zeta");
    const after = f.view();
    expect(find(after, element => element.type === "select")).toBeUndefined();
    expect(statusText(after)).toBe("Profil „Zeta“ zugeordnet.");
    expect(button(after, "Ändern")).toBeDefined();
  });
  it("removes the assignment when Automatisch is chosen", () => {
    const f = field({ assignment: "Zeta" });
    const select = open(f);
    expect(select().props.value).toBe("profile:Zeta");
    call(select(), "onChange", pick("auto"));
    call(button(f.view(), "Übernehmen"), "onClick");
    expect(f.onAssign).toHaveBeenCalledExactlyOnceWith(undefined);
    expect(statusText(f.view())).toBe("Automatische Zuordnung aktiv.");
  });
  it("stores the empty string for Kein Profil", () => {
    const f = field();
    const select = open(f);
    call(select(), "onChange", pick("none"));
    call(button(f.view(), "Übernehmen"), "onClick");
    expect(f.onAssign).toHaveBeenCalledExactlyOnceWith("");
    expect(statusText(f.view())).toBe("Kein Profil zugeordnet.");
  });
  // One field per test: the hook slots are only reset between tests.
  it("preselects the stored no-profile choice", () => {
    expect(open(field({ assignment: "" }))().props.value).toBe("none");
  });
  it("preselects automatic for a vanished profile", () => {
    expect(open(field({ assignment: "Gone" }))().props.value).toBe("auto");
  });
  it("closes without a change on Abbrechen and on Escape", () => {
    const f = field();
    open(f);
    call(button(f.view(), "Abbrechen"), "onClick");
    expect(find(f.view(), element => element.type === "select")).toBeUndefined();
    open(f);
    const box = find(f.view(), element => typeof element.props.onKeyDown === "function")!;
    const escape = { key: "Escape", target: { tagName: "SELECT" }, preventDefault: vi.fn(), stopPropagation: vi.fn() };
    call(box, "onKeyDown", escape);
    expect(escape.stopPropagation).toHaveBeenCalledOnce();
    expect(find(f.view(), element => element.type === "select")).toBeUndefined();
    expect(f.onAssign).not.toHaveBeenCalled();
    expect(statusText(f.view())).toBe("");
  });
  it("offers no change without onAssign and none for an archived entry", () => {
    expect(button(field({ onAssign: undefined }).view(), "Ändern")).toBeUndefined();
    expect(button(field({ readOnly: true }).view(), "Ändern")).toBeUndefined();
  });
});

describe("profile field: saving data as a profile", () => {
  const subject = org({ organization: "Other AG", locality: " Hamburg ", country: "de" });
  const existing = [profile("Muster GmbH")];
  function field(props: Partial<ProfileFieldProps> = {}) {
    const onProfilesChange = vi.fn();
    const current: ProfileFieldProps = { subject, profiles: existing, onProfilesChange, onAssign: vi.fn(), ...props };
    const view = () => render(() => CertificateProfileField(current));
    call(button(view(), "Als Profil speichern"), "onClick");
    const input = () => find(view(), element => element.type === "input")!;
    const save = () => call(button(view(), "Speichern"), "onClick");
    return { onProfilesChange, view, input, save };
  }
  it("prefills the name with the organisation and shows what is taken over", () => {
    const f = field();
    expect(f.input().props.value).toBe("Other AG");
    const hint = find(f.view(), element => typeof element.props.children === "string" && String(element.props.children).startsWith("Übernimmt"));
    expect(hint?.props.children).toBe("Übernimmt O, L, ST und C: Other AG · Hamburg · Berlin · de");
  });
  it("appends the trimmed profile with an upper-case country", () => {
    const f = field();
    f.save();
    expect(f.onProfilesChange).toHaveBeenCalledExactlyOnceWith([...existing, { name: "Other AG", organization: "Other AG", locality: "Hamburg", state: "Berlin", country: "DE" }]);
    expect(statusText(f.view())).toBe("Profil „Other AG“ gespeichert.");
    expect(find(f.view(), element => element.type === "input")).toBeUndefined();
  });
  it("saves under an edited name", () => {
    const f = field();
    call(f.input(), "onChange", pick("  Hamburg Büro  "));
    f.save();
    expect(f.onProfilesChange.mock.calls[0][0].at(-1).name).toBe("Hamburg Büro");
  });
  it("reports a duplicate name at the field and does not save", () => {
    const f = field();
    call(f.input(), "onChange", pick("muster gmbh"));
    f.save();
    expect(f.onProfilesChange).not.toHaveBeenCalled();
    expect(alertText(f.view())).toBe("Ein Profil mit diesem Namen gibt es schon.");
    expect(f.input().props["aria-invalid"]).toBe(true);
    expect(f.input().props["aria-describedby"]).toBe("profile-test-error");
    call(f.input(), "onChange", pick("Hamburg"));
    expect(alertText(f.view())).toBeUndefined();
    f.save();
    expect(f.onProfilesChange).toHaveBeenCalledOnce();
  });
  it("requires a name", () => {
    const f = field();
    call(f.input(), "onChange", pick("   "));
    f.save();
    expect(f.onProfilesChange).not.toHaveBeenCalled();
    expect(alertText(f.view())).toBe("Profilnamen eingeben.");
  });
  it("rejects a new profile beyond the limit", () => {
    const many = Array.from({ length: 50 }, (_, index) => profile(`P${index}`, { organization: `Org ${index}` }));
    const f = field({ profiles: many });
    f.save();
    expect(f.onProfilesChange).not.toHaveBeenCalled();
    expect(alertText(f.view())).toBe("Höchstens 50 Profile.");
  });
  const tooLong = "Organisation, Ort oder Bundesland sind länger als 64 Zeichen; als Profil nicht speicherbar.";
  const unsavable = (subjectValue: SubjectOrg) =>
    render(() => CertificateProfileField({ subject: subjectValue, profiles: existing, onProfilesChange: vi.fn(), onAssign: vi.fn() }));
  const hintText = (tree: ReactNode) => find(tree, element => element.type === "p" && element.props.role === undefined && typeof element.props.className === "string" && element.props.className.includes("cert-hint"))?.props.children;
  it("offers no saving for a country that is not a two-letter code and says why", () => {
    const tree = unsavable(org({ organization: "Other AG", country: "DEU" }));
    expect(button(tree, "Als Profil speichern")).toBeUndefined();
    expect(button(tree, "Ändern")).toBeDefined();
    expect(hintText(tree)).toBe("Land besteht aus zwei Buchstaben, zum Beispiel DE.");
  });
  it("offers no saving for an organisation longer than 64 characters and says why", () => {
    const tree = unsavable(org({ organization: "x".repeat(65) }));
    expect(button(tree, "Als Profil speichern")).toBeUndefined();
    expect(hintText(tree)).toBe(tooLong);
  });
  it("offers no saving for a locality longer than 64 characters", () => {
    const tree = unsavable(org({ organization: "Other AG", locality: "x".repeat(65) }));
    expect(button(tree, "Als Profil speichern")).toBeUndefined();
    expect(hintText(tree)).toBe(tooLong);
  });
  it("shows no hint when saving is possible", () => {
    const tree = unsavable(org({ organization: "Other AG" }));
    expect(button(tree, "Als Profil speichern")).toBeDefined();
    expect(hintText(tree)).toBeUndefined();
  });
  it("accepts exactly 64 characters", () => {
    const f = field({ subject: org({ organization: "Other AG", state: "x".repeat(64) }) });
    f.save();
    expect(f.onProfilesChange).toHaveBeenCalledOnce();
  });
  it("closes without saving on Abbrechen", () => {
    const f = field();
    call(button(f.view(), "Abbrechen"), "onClick");
    expect(f.onProfilesChange).not.toHaveBeenCalled();
    expect(button(f.view(), "Als Profil speichern")).toBeDefined();
  });
});

describe("request tab: profile selection while typing", () => {
  const alpha = profile("Alpha");
  function request(profiles: CertOrgProfile[]) {
    const onProfilesChange = vi.fn();
    const view = () => render(() => RequestSection({ folder: "/certs", profiles, onProfilesChange, onChooseFolder: noop, onCopy: async () => true, onOverview: noop }));
    const type = (id: string, value: string) => call(withId(view(), id), "onChange", value);
    const typeAll = (values: SubjectOrg) => {
      type("cert-req-organization", values.organization); type("cert-req-locality", values.locality);
      type("cert-req-state", values.state); type("cert-req-country", values.country);
    };
    const selected = () => find(view(), element => element.type === "select" && element.props.id === "cert-req-profile")!.props.value;
    return { onProfilesChange, view, type, typeAll, selected };
  }
  it("selects the profile once the typed data matches and announces it", () => {
    const r = request([alpha, profile("Zeta", { organization: "Zeta Corp" })]);
    expect(r.selected()).toBe("");
    r.type("cert-req-organization", "  muster   GMBH ");
    r.type("cert-req-locality", "berlin");
    r.type("cert-req-state", "Berlin");
    expect(r.selected()).toBe("");
    expect(statusText(r.view())).toBeUndefined();
    r.type("cert-req-country", "de");
    expect(r.selected()).toBe("Alpha");
    expect(statusText(r.view())).toBe("Angaben passen zu Profil „Alpha“ – ausgewählt.");
    // The typed text stays as typed.
    expect(withId(r.view(), "cert-req-country")!.props.value).toBe("de");
    expect(withId(r.view(), "cert-req-organization")!.props.value).toBe("  muster   GMBH ");
  });
  it("does not select anything for data that fits no profile", () => {
    const r = request([alpha]);
    r.typeAll(org({ organization: "Nobody" }));
    expect(r.selected()).toBe("");
    expect(statusText(r.view())).toBeUndefined();
  });
  it("leaves a profile chosen by hand alone, also after choosing none", () => {
    const r = request([alpha, profile("Beta", { organization: "Beta AG" })]);
    call(find(r.view(), element => element.type === "select" && element.props.id === "cert-req-profile"), "onChange", pick(""));
    r.typeAll(org());
    expect(r.selected()).toBe("");
    expect(statusText(r.view())).toBeUndefined();
  });
  it("keeps a profile that is already selected", () => {
    const r = request([profile("Default", { organization: "Default AG", isDefault: true }), alpha]);
    expect(r.selected()).toBe("Default");
    r.typeAll(org());
    expect(r.selected()).toBe("Default");
    expect(statusText(r.view())).toBeUndefined();
  });
  describe("re-evaluating an automatic selection", () => {
    const a = profile("A", { organization: "Acme", locality: "", state: "", country: "" });
    const b = profile("B", { organization: "Acme", locality: "Berlin", state: "Berlin", country: "DE" });
    it("replaces a less complete match once the data fits a better one", () => {
      const r = request([a, b]);
      r.type("cert-req-organization", "Acme");
      expect(r.selected()).toBe("A");
      expect(statusText(r.view())).toBe("Angaben passen zu Profil „A“ – ausgewählt.");
      r.type("cert-req-locality", "Berlin");
      r.type("cert-req-state", "Berlin");
      r.type("cert-req-country", "DE");
      expect(r.selected()).toBe("B");
      expect(statusText(r.view())).toBe("Angaben passen zu Profil „B“ – ausgewählt.");
      expect(withId(r.view(), "cert-req-locality")!.props.value).toBe("Berlin");
    });
    it("clears the selection and its status when the data no longer fits", () => {
      const r = request([a]);
      r.type("cert-req-organization", "Acme");
      expect(r.selected()).toBe("A");
      r.type("cert-req-organization", "Acme2");
      expect(r.selected()).toBe("");
      expect(statusText(r.view())).toBeUndefined();
      expect(withId(r.view(), "cert-req-organization")!.props.value).toBe("Acme2");
    });
    it("selects again after it was cleared", () => {
      const r = request([a]);
      r.type("cert-req-organization", "Acme");
      r.type("cert-req-organization", "Acme2");
      r.type("cert-req-organization", "acme");
      expect(r.selected()).toBe("A");
    });
    it("does not touch a profile picked by hand after an automatic selection", () => {
      const r = request([a, b]);
      r.type("cert-req-organization", "Acme");
      call(find(r.view(), element => element.type === "select" && element.props.id === "cert-req-profile"), "onChange", pick("B"));
      r.type("cert-req-organization", "Other");
      expect(r.selected()).toBe("B");
    });
    it("does not re-select after choosing no profile by hand", () => {
      const r = request([a, b]);
      r.type("cert-req-organization", "Acme");
      call(find(r.view(), element => element.type === "select" && element.props.id === "cert-req-profile"), "onChange", pick(""));
      r.type("cert-req-organization", "Acme ");
      expect(r.selected()).toBe("");
    });
  });
});

describe("request tab: rename and delete pass the change on", () => {
  const profiles = [profile("Alpha"), profile("Beta", { organization: "Beta AG" })];
  function request() {
    const onProfilesChange = vi.fn();
    const view = () => render(() => RequestSection({ folder: "/certs", profiles, onProfilesChange, onChooseFolder: noop, onCopy: async () => true, onOverview: noop }));
    call(find(view(), element => element.type === "select" && element.props.id === "cert-req-profile"), "onChange", pick("Alpha"));
    return { onProfilesChange, view };
  }
  it("reports a delete with the profile name", () => {
    const r = request();
    call(button(r.view(), "Profil löschen"), "onClick");
    expect(r.onProfilesChange).toHaveBeenCalledExactlyOnceWith([profiles[1]], { kind: "delete", name: "Alpha" });
  });
  it("reports a rename with old and new name", () => {
    const r = request();
    call(button(r.view(), "Profil bearbeiten"), "onClick");
    const editor = find(r.view(), element => typeof element.props.onSave === "function")!;
    call(editor, "onSave", { ...profiles[0], name: "Renamed" });
    expect(r.onProfilesChange).toHaveBeenCalledExactlyOnceWith([{ ...profiles[0], name: "Renamed" }, profiles[1]], { kind: "rename", from: "Alpha", to: "Renamed" });
  });
  it("reports no change when only the data of a profile is edited", () => {
    const r = request();
    call(button(r.view(), "Profil bearbeiten"), "onClick");
    call(find(r.view(), element => typeof element.props.onSave === "function"), "onSave", { ...profiles[0], locality: "Hamburg" });
    expect(r.onProfilesChange).toHaveBeenCalledExactlyOnceWith([{ ...profiles[0], locality: "Hamburg" }, profiles[1]], undefined);
  });
});

describe("certificate tool: assignments follow profile and entry changes", () => {
  const assignments = { "Kunde A/x": "Alpha", y: "Beta", z: "" };
  const settings = { ...defaultSettings, certStoreFolder: "/certs", certOrgProfiles: [profile("Alpha"), profile("Beta")], certProfileAssignments: assignments };
  function tool() {
    const onSettingsChange = vi.fn();
    const tree = render(() => CertificateTool({ settings, onSettingsChange }));
    // The update functions run against the current settings, which differ from the ones of the render (an extra key stored meanwhile).
    const latest = (index = 0) => (onSettingsChange.mock.calls[index][0] as (current: typeof settings) => Record<string, unknown>)({ ...settings, certProfileAssignments: current });
    return { tree, onSettingsChange, latest };
  }
  const current = { ...assignments, extra: "Beta" };
  const list = [profile("Alpha2"), profile("Beta")];

  it("renames the profile in the assignments in the same update", () => {
    const t = tool();
    call(find(t.tree, element => element.type === RequestSection), "onProfilesChange", list, { kind: "rename", from: "Alpha", to: "Alpha2" });
    expect(t.onSettingsChange).toHaveBeenCalledOnce();
    expect(t.latest()).toEqual({ certOrgProfiles: list, certProfileAssignments: { "Kunde A/x": "Alpha2", y: "Beta", z: "", extra: "Beta" } });
  });
  it("drops the assignments of a deleted profile in the same update", () => {
    const t = tool();
    call(find(t.tree, element => element.type === RequestSection), "onProfilesChange", [profile("Beta")], { kind: "delete", name: "Alpha" });
    expect(t.onSettingsChange).toHaveBeenCalledOnce();
    expect(t.latest()).toEqual({ certOrgProfiles: [profile("Beta")], certProfileAssignments: { y: "Beta", z: "", extra: "Beta" } });
  });
  it("leaves the assignments out when only the profile list changes", () => {
    const t = tool();
    call(find(t.tree, element => element.type === RequestSection), "onProfilesChange", list);
    expect(t.latest()).toEqual({ certOrgProfiles: list });
  });
  it("saves a profile from the viewer without touching the assignments", () => {
    const t = tool();
    const view = find(t.tree, element => typeof element.type === "function" && element.type.name === "ViewSection")!;
    expect(view.props.profiles).toBe(settings.certOrgProfiles);
    call(view, "onProfilesChange", list);
    expect(t.latest()).toEqual({ certOrgProfiles: list });
  });
  it("drops the choices of archived entries in one update", () => {
    const t = tool();
    call(find(t.tree, element => element.type === CertificateOverview), "onAssignmentsDrop", ["Kunde A/x", "z", "unknown"]);
    expect(t.onSettingsChange).toHaveBeenCalledOnce();
    expect(t.latest()).toEqual({ certProfileAssignments: { y: "Beta", extra: "Beta" } });
  });
  it("stores, clears and moves the choice of an entry through the overview", () => {
    const t = tool();
    const overviewElement = () => find(t.tree, element => element.type === CertificateOverview);
    expect(overviewElement()!.props.assignments).toBe(assignments);
    call(overviewElement(), "onAssign", "new", "Beta");
    call(overviewElement(), "onAssign", "y", undefined);
    call(overviewElement(), "onAssign", "z", "Alpha");
    call(overviewElement(), "onAssignmentMove", "Kunde A/x", "Kunde B/x");
    expect(t.latest(0)).toEqual({ certProfileAssignments: { ...current, new: "Beta" } });
    expect(t.latest(1)).toEqual({ certProfileAssignments: { "Kunde A/x": "Alpha", z: "", extra: "Beta" } });
    expect(t.latest(2)).toEqual({ certProfileAssignments: { ...current, z: "Alpha" } });
    expect(t.latest(3)).toEqual({ certProfileAssignments: { y: "Beta", z: "", extra: "Beta", "Kunde B/x": "Alpha" } });
  });
});

describe("overview: assignment key of an entry card", () => {
  const entry: StoreEntry = {
    folderName: "example.com-2026-12-03", path: "/certs/Kunde A/example.com-2026-12-03", domain: "example.com", created: "2026-12-03", project: "Kunde A",
    csr: { file: "a.csr", names: ["example.com"], keyDescription: "RSA 3072", subjectOrg: org() }, key: null, certificate: null, errors: [],
  };
  const key = "Kunde A/example.com-2026-12-03";
  function card(assignments: Record<string, string>) {
    const onAssign = vi.fn();
    const tree = render(() => CertificateOverview({
      folder: "/certs", active: true, view: defaultOverviewView, npmConnections: [], serverConnections: [], onServerChange: noop, sessions: [], npmPromptChannel: vi.fn(), onChooseFolder: noop, onView: noop,
      onViewChange: noop, onCopy: async () => true, onNpmChange: noop, profiles: [profile("Alpha")], onProfilesChange: noop, assignments, onAssign, onAssignmentMove: noop, onAssignmentsDrop: noop,
    }));
    const results = find(tree, element => element.type === OverviewResults)!;
    const rendered = (results.props.renderEntry as (entry: StoreEntry) => El)(entry);
    return { onAssign, field: rendered.props.profile as ProfileFieldProps };
  }
  it("binds the assignment to project and folder", () => {
    const { field, onAssign } = card({ [key]: "Alpha" });
    expect(field.assignment).toBe("Alpha");
    field.onAssign!("Alpha");
    field.onAssign!(undefined);
    field.onAssign!("");
    expect(onAssign.mock.calls).toEqual([[key, "Alpha"], [key, undefined], [key, ""]]);
  });
  it("shows an entry without a stored choice as automatic", () => {
    expect(card({ "other/folder": "Alpha" }).field.assignment).toBeUndefined();
  });
  it("gives a main-store entry no read-only flag", () => {
    expect(card({}).field.readOnly).toBeUndefined();
  });
});

describe("overview: store reloads", () => {
  it("reloads silently on store changes, shows manual loading, and ignores events while inactive", async () => {
    const list = vi.mocked(listStore);
    list.mockReset().mockResolvedValue({ entries: [], projects: [], truncated: false });
    const subscription = vi.mocked(listen);
    subscription.mockReset().mockResolvedValue(noop);
    const view = (active: boolean) => render(() => CertificateOverview({
      folder: "/certs", active, view: defaultOverviewView, npmConnections: [], serverConnections: [], onServerChange: noop,
      sessions: [], npmPromptChannel: vi.fn(), onChooseFolder: noop, onView: noop, onViewChange: noop, onCopy: async () => true,
      onNpmChange: noop, profiles: [], onProfilesChange: noop, assignments: {}, onAssign: noop, onAssignmentMove: noop, onAssignmentsDrop: noop,
    }));
    const loading = (tree: ReactNode) => find(tree, element => element.props.role === "status" && element.props.children === "Lädt…");
    const effects: NonNullable<typeof hooks.effects> = [];
    hooks.effects = effects;
    view(true);
    hooks.effects = undefined;
    const cleanups = effects.map(effect => effect());
    try {
      expect(loading(view(true))).toBeDefined();
      await vi.waitFor(() => expect(loading(view(true))).toBeUndefined());
      expect(list).toHaveBeenCalledTimes(1);

      const listener = subscription.mock.calls.find(([event]) => event === STORE_CHANGED_EVENT)?.[1];
      expect(listener).toBeDefined();
      const emitChange = () => listener!({ event: STORE_CHANGED_EVENT, id: 1, payload: undefined });
      emitChange();
      expect(list).toHaveBeenCalledTimes(2);
      expect(loading(view(true))).toBeUndefined();
      expect(button(view(true), "Aktualisieren")?.props.disabled).toBe(false);

      call(button(view(true), "Aktualisieren"), "onClick");
      expect(list).toHaveBeenCalledTimes(3);
      expect(loading(view(true))).toBeDefined();
      expect(button(view(true), "Aktualisieren")?.props.disabled).toBe(true);
      await vi.waitFor(() => expect(loading(view(true))).toBeUndefined());

      view(false);
      emitChange();
      expect(list).toHaveBeenCalledTimes(3);
    } finally {
      cleanups.forEach(cleanup => cleanup?.());
    }
  });
});

describe("overview: assignments follow archive, restore and move", () => {
  const entry: StoreEntry = {
    folderName: "example.com-2026-12-03", path: "/certs/Kunde A/example.com-2026-12-03", domain: "example.com", created: "2026-12-03", project: "Kunde A",
    csr: { file: "a.csr", names: ["example.com"], keyDescription: "RSA 3072", subjectOrg: org() }, key: null, certificate: null, errors: [],
  };
  const key = "Kunde A/example.com-2026-12-03";
  function overview() {
    const onAssignmentsDrop = vi.fn();
    const onAssignmentMove = vi.fn();
    const view = () => render(() => CertificateOverview({
      folder: "/certs", active: true, view: defaultOverviewView, npmConnections: [], serverConnections: [], onServerChange: noop, sessions: [], npmPromptChannel: vi.fn(), onChooseFolder: noop, onView: noop,
      onViewChange: noop, onCopy: async () => true, onNpmChange: noop, profiles: [profile("Alpha")], onProfilesChange: noop, assignments: { [key]: "Alpha" },
      onAssign: noop, onAssignmentMove, onAssignmentsDrop,
    }));
    const results = find(view(), element => element.type === OverviewResults)!;
    const card = (results.props.renderEntry as (entry: StoreEntry) => El)(entry);
    const dialog = () => find(view(), element => element.type === CertificateRemoveDialog);
    // The refresh button loads the (mocked) list; the toolbar and the move dialog only exist with a list.
    const loaded = async () => {
      call(button(view(), "Aktualisieren"), "onClick");
      await vi.waitFor(() => expect(find(view(), element => element.type === OverviewToolbar)).toBeDefined());
    };
    return { onAssignmentsDrop, onAssignmentMove, card, dialog, view, loaded };
  }
  beforeEach(() => {
    for (const mock of [storeRemoveInfo, archiveStoreFolder, restoreStoreFolder, listStore, listStoreArchive]) vi.mocked(mock).mockReset();
    vi.mocked(storeRemoveInfo).mockResolvedValue({ requests: 1, keys: 0, certificates: 0, unknown: 0, validCertificates: [] });
    vi.mocked(listStore).mockResolvedValue({ entries: [], projects: [], truncated: false });
  });
  it("drops the key of the archived entry in one call", async () => {
    vi.mocked(archiveStoreFolder).mockResolvedValue("/certs/_archive/Kunde A/example.com-2026-12-03");
    const o = overview();
    call(o.card, "onArchive");
    await vi.waitFor(() => expect(o.dialog()).toBeDefined());
    expect(o.onAssignmentsDrop).not.toHaveBeenCalled();
    call(o.dialog(), "onConfirm");
    await vi.waitFor(() => expect(o.onAssignmentsDrop).toHaveBeenCalledExactlyOnceWith([key]));
  });
  it("keeps the key when archiving fails", async () => {
    vi.mocked(archiveStoreFolder).mockRejectedValue("FAILED");
    const o = overview();
    call(o.card, "onArchive");
    await vi.waitFor(() => expect(o.dialog()).toBeDefined());
    call(o.dialog(), "onConfirm");
    // After a failure the list is reloaded: that is the last step of the flow.
    await vi.waitFor(() => expect(vi.mocked(listStore)).toHaveBeenCalled());
    expect(vi.mocked(archiveStoreFolder)).toHaveBeenCalledOnce();
    expect(o.onAssignmentsDrop).not.toHaveBeenCalled();
  });

  // The archive section is only built with an open archive; the restore button lives on its cards.
  async function restoreCard(archived: StoreEntry) {
    vi.mocked(listStoreArchive).mockResolvedValue({ entries: [archived], projects: [], truncated: false, archived: true, root: "/certs/_archive" });
    const o = overview();
    await o.loaded();
    call(find(o.view(), element => element.type === OverviewToolbar), "onToggleArchive");
    await vi.waitFor(() => expect(find(o.view(), element => element.type === OverviewStoreSections)?.props.archive).toBeTruthy());
    const sections = find(o.view(), element => element.type === OverviewStoreSections)!;
    const archive = find(sections.props.archive as ReactNode, element => element.type === OverviewArchive)!;
    return { o, card: (archive.props.renderEntry as (entry: StoreEntry) => El)(archived) };
  }
  it("drops the key under the restored name, also a changed one, for an entry inside a project", async () => {
    vi.mocked(restoreStoreFolder).mockResolvedValue("/certs/Kunde A/example.com-2026-12-03-2");
    const { o, card } = await restoreCard(entry);
    call(card, "onRestore");
    await vi.waitFor(() => expect(o.onAssignmentsDrop).toHaveBeenCalledExactlyOnceWith(["Kunde A/example.com-2026-12-03-2"]));
  });
  it("drops the key of a restored entry without a project", async () => {
    vi.mocked(restoreStoreFolder).mockResolvedValue("/certs/example.com-2026-12-03-2");
    const { o, card } = await restoreCard({ ...entry, project: null, path: "/certs/_archive/example.com-2026-12-03" });
    call(card, "onRestore");
    await vi.waitFor(() => expect(o.onAssignmentsDrop).toHaveBeenCalledExactlyOnceWith(["example.com-2026-12-03-2"]));
  });
  it("moves the stored choice when the dialog reports a move, and closes the dialog on the UI callback", async () => {
    vi.mocked(listStore).mockResolvedValue({ entries: [entry], projects: ["Kunde A", "Kunde B"], truncated: false });
    const o = overview();
    await o.loaded();
    call(o.card, "onMove");
    const dialog = () => find(o.view(), element => element.type === MoveDialog);
    expect(dialog()).toBeDefined();
    call(dialog(), "onMoveDone", entry, { project: "Kunde B", folderName: "example.com-2026-12-03" });
    expect(o.onAssignmentMove).toHaveBeenCalledExactlyOnceWith(key, "Kunde B/example.com-2026-12-03");
    // The UI callback is separate: the dialog is still there until it is called.
    expect(dialog()).toBeDefined();
    call(dialog(), "onMoved", entry);
    expect(dialog()).toBeUndefined();
    expect(o.onAssignmentMove).toHaveBeenCalledOnce();
  });
});

describe("overview: folder hint (#89)", () => {
  const overview = (guide: typeof defaultOverviewView.guide, onViewChange: (view: typeof defaultOverviewView) => void = noop) => render(() => CertificateOverview({
    folder: "/certs", active: true, view: { ...defaultOverviewView, guide }, npmConnections: [], serverConnections: [], onServerChange: noop,
    sessions: [], npmPromptChannel: vi.fn(), onChooseFolder: noop, onView: noop, onViewChange, onCopy: async () => true,
    onNpmChange: noop, profiles: [], onProfilesChange: noop, assignments: {}, onAssign: noop, onAssignmentMove: noop, onAssignmentsDrop: noop,
  }));
  const hint = (tree: ReactNode) => find(tree, element => element.props.id === "cert-overview-guide");
  const toggle = (tree: ReactNode) => find(tree, element => element.type === "button" && element.props["aria-controls"] === "cert-overview-guide")!;
  it("follows the stored choice and stores the next one", () => {
    const onViewChange = vi.fn();
    const open = overview("open", onViewChange);
    expect(hint(open)).toBeDefined();
    expect(toggle(open).props["aria-expanded"]).toBe(true);
    (toggle(open).props.onClick as () => void)();
    expect(onViewChange).toHaveBeenLastCalledWith({ ...defaultOverviewView, guide: "closed" });

    const closed = overview("closed", onViewChange);
    expect(hint(closed)).toBeUndefined();
    (toggle(closed).props.onClick as () => void)();
    expect(onViewChange).toHaveBeenLastCalledWith({ ...defaultOverviewView, guide: "open" });
  });
  it("keeps the hint closed in auto mode until the folder is known to be empty", () => {
    expect(hint(overview("auto"))).toBeUndefined();
  });
});
