import type { IconName } from "../components/Icon";
import type { TextKey } from "../i18n";

/** Sections of the one sidebar, in icon order; the View menu lists the same ones (#94). */
export const sidebarSections: { name: TextKey; icon: IconName; placeholder: TextKey }[] = [
  { name: "sidebar.sessions", icon: "star", placeholder: "sidebar.placeholder.sessions" },
  { name: "sidebar.tools", icon: "tools", placeholder: "sidebar.placeholder.tools" },
  { name: "sidebar.macros", icon: "macros", placeholder: "sidebar.placeholder.macros" },
  { name: "sidebar.ssh", icon: "globe", placeholder: "sidebar.placeholder.ssh" },
];
export const SESSIONS_SECTION = 0;
