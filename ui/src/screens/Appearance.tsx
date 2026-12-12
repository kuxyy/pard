import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type CSSProperties,
  type KeyboardEvent,
} from "react";
import { BUILT_IN_THEMES, COLOR_TOKENS, DEFAULT_THEME, type ColorToken, type ThemeFile } from "../themes/tokens.ts";
import { isValidHex } from "../themes/contrast.ts";
import {
  TOKEN_GROUPS,
  applyAppearance,
  applyLiveThemePreview,
  auditUserTheme,
  duplicateTheme,
  formatFontStack,
  normalizeSystemFonts,
  parseThemeJson,
  resolveAppearance,
  themeToCssVars,
  type AppearanceView,
  type UserThemeView,
} from "../themes/appearance.ts";
import "./Appearance.css";

export interface AppearanceProps {
  /** Whether the modal is currently open. When `false`, nothing is rendered. */
  open: boolean;
  /** Current persisted appearance (`commands.appearance()`). */
  appearance: AppearanceView;
  /** Installed system font families (`commands.systemFonts()`). */
  systemFonts: readonly string[];
  /** Persist updated appearance (`commands.setAppearance(next)`). */
  onSave: (next: AppearanceView) => void | Promise<void>;
  /** Called when the modal closes (Cancel, Escape, outside click, or after Save). */
  onClose: () => void;
  /** Optional element to restore focus to when closing. */
  returnFocusTo?: HTMLElement | null;
}

type ModalMode =
  | { kind: "main" }
  | { kind: "edit"; originalName: string | null; fallback: ThemeFile; theme: UserThemeView }
  | { kind: "import" };

const FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function getFocusableElements(container: HTMLElement | null): HTMLElement[] {
  if (!container) return [];
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (el) => el.offsetParent !== null || el === document.activeElement,
  );
}

/**
 * Appearance settings modal (ADR-0009, docs/design.md).
 * Lets users pick among five built-in Ayu/Gruvbox themes, duplicate and edit all 28 semantic
 * tokens with live preview and safe cancel, import validated theme JSON, and choose UI and
 * mono fonts independently from bundled Geist or installed system fonts.
 */
export function Appearance({
  open,
  appearance,
  systemFonts,
  onSave,
  onClose,
  returnFocusTo,
}: AppearanceProps) {
  if (!open) return null;
  return (
    <OpenAppearance
      appearance={appearance}
      systemFonts={systemFonts}
      onSave={onSave}
      onClose={onClose}
      returnFocusTo={returnFocusTo}
    />
  );
}

function OpenAppearance({
  appearance,
  systemFonts,
  onSave,
  onClose,
  returnFocusTo,
}: Omit<AppearanceProps, "open">) {
  // Snapshot the persisted appearance at open so Cancel/Esc/unmount always reverts cleanly.
  const [initialAppearance] = useState<AppearanceView>(() => appearance);
  const committedRef = useRef(false);

  const initialResolved = useMemo(() => resolveAppearance(initialAppearance), [initialAppearance]);
  const [draft, setDraft] = useState<AppearanceView>(() => ({
    theme: initialResolved.theme.name,
    ui_font: initialAppearance.ui_font,
    mono_font: initialAppearance.mono_font,
    themes: initialResolved.validUserThemes.map((t) => ({
      name: t.name,
      kind: t.kind,
      colors: { ...t.colors },
    })),
  }));

  const [mode, setMode] = useState<ModalMode>({ kind: "main" });
  const [tokenFilter, setTokenFilter] = useState("");
  const [importText, setImportText] = useState("");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

  const dialogRef = useRef<HTMLElement>(null);
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const capturedFocusRef = useRef<HTMLElement | null>(null);
  const baseId = useId();
  const titleId = `${baseId}-title`;

  // Capture focus before open and move focus inside the dialog (StrictMode-safe).
  useLayoutEffect(() => {
    if (returnFocusTo !== undefined) {
      capturedFocusRef.current = returnFocusTo;
    } else if (
      capturedFocusRef.current === null &&
      document.activeElement instanceof HTMLElement &&
      !dialogRef.current?.contains(document.activeElement)
    ) {
      capturedFocusRef.current = document.activeElement;
    }
    const selectedThemeBtn = dialogRef.current?.querySelector<HTMLElement>(
      '.appearance-theme-select[aria-pressed="true"]',
    );
    const focusables = getFocusableElements(dialogRef.current);
    (selectedThemeBtn ?? focusables[0] ?? closeButtonRef.current)?.focus();
  }, [returnFocusTo]);

  const restoreFocus = useCallback(() => {
    const target = returnFocusTo !== undefined ? returnFocusTo : capturedFocusRef.current;
    if (target && target.isConnected) {
      target.focus();
    }
  }, [returnFocusTo]);

  // Live preview: reflect draft or in-progress theme edits immediately on documentElement.
  useEffect(() => {
    if (mode.kind === "edit") {
      applyLiveThemePreview(mode.theme, { ui_font: draft.ui_font, mono_font: draft.mono_font }, mode.fallback);
    } else {
      applyAppearance(draft);
    }
  }, [draft, mode]);

  // Safe unmount guard: if the modal closes without saving, restore the initial appearance.
  useEffect(() => {
    return () => {
      if (!committedRef.current) {
        applyAppearance(initialAppearance);
      }
    };
  }, [initialAppearance]);

  const cancelModal = useCallback(() => {
    committedRef.current = false;
    applyAppearance(initialAppearance);
    onClose();
    restoreFocus();
  }, [initialAppearance, onClose, restoreFocus]);

  // Close on outside click.
  useLayoutEffect(() => {
    const onMouseDown = (e: MouseEvent) => {
      if (e.target instanceof Node && !dialogRef.current?.contains(e.target)) {
        cancelModal();
      }
    };
    window.addEventListener("mousedown", onMouseDown);
    return () => window.removeEventListener("mousedown", onMouseDown);
  }, [cancelModal]);

  const handleSave = useCallback(async () => {
    if (saving) return;
    setSaving(true);
    setSaveError(null);
    try {
      await onSave(draft);
      committedRef.current = true;
      applyAppearance(draft);
      onClose();
      restoreFocus();
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : "Could not save appearance settings.");
    } finally {
      setSaving(false);
    }
  }, [draft, onClose, onSave, restoreFocus, saving]);

  const existingCustomNames = useMemo(() => new Set(draft.themes.map((t) => t.name)), [draft.themes]);

  const openDuplicate = useCallback(
    (source: ThemeFile) => {
      const copy = duplicateTheme(source, existingCustomNames);
      setTokenFilter("");
      setMode({
        kind: "edit",
        originalName: null,
        fallback: source,
        theme: { name: copy.name, kind: copy.kind, colors: { ...copy.colors } },
      });
    },
    [existingCustomNames],
  );

  const openEdit = useCallback((theme: ThemeFile) => {
    setTokenFilter("");
    setMode({
      kind: "edit",
      originalName: theme.name,
      fallback: theme,
      theme: { name: theme.name, kind: theme.kind, colors: { ...theme.colors } },
    });
  }, []);

  const deleteCustomTheme = useCallback((name: string) => {
    setDraft((prev) => {
      const remaining = prev.themes.filter((t) => t.name !== name);
      return {
        ...prev,
        theme: prev.theme === name ? DEFAULT_THEME.name : prev.theme,
        themes: remaining,
      };
    });
  }, []);

  // Validate the currently edited theme (including duplicate custom name check).
  const editAudit = useMemo(() => {
    if (mode.kind !== "edit") return null;
    const base = auditUserTheme(mode.theme);
    const trimmed = mode.theme.name.trim();
    const collidesOtherCustom = draft.themes.some(
      (t) => t.name.toLowerCase() === trimmed.toLowerCase() && t.name !== mode.originalName,
    );
    if (!collidesOtherCustom) return base;
    return {
      valid: false,
      problems: [
        {
          kind: "meta" as const,
          message: `name: custom theme "${trimmed}" already exists; choose a different name`,
        },
        ...base.problems,
      ],
    };
  }, [draft.themes, mode]);

  const invalidEditTokens = useMemo(() => {
    const set = new Set<ColorToken>();
    if (!editAudit) return set;
    for (const p of editAudit.problems) {
      if (p.token) set.add(p.token);
      if (p.bgToken) set.add(p.bgToken);
    }
    return set;
  }, [editAudit]);

  const applyEditedTheme = useCallback(() => {
    if (mode.kind !== "edit" || !editAudit?.valid) return;
    const cleanedColors: Record<string, string> = {};
    for (const token of COLOR_TOKENS) {
      cleanedColors[token] = (mode.theme.colors[token] as string).toUpperCase();
    }
    const nextTheme: UserThemeView = {
      name: mode.theme.name.trim(),
      kind: mode.theme.kind,
      colors: cleanedColors,
    };

    setDraft((prev) => {
      const filtered = prev.themes.filter((t) => t.name !== mode.originalName && t.name !== nextTheme.name);
      return {
        ...prev,
        theme: nextTheme.name,
        themes: [...filtered, nextTheme],
      };
    });
    setMode({ kind: "main" });
  }, [editAudit, mode]);

  const importResult = useMemo(() => {
    if (mode.kind !== "import") return null;
    return parseThemeJson(importText);
  }, [importText, mode.kind]);

  const commitImport = useCallback(() => {
    if (mode.kind !== "import" || !importResult?.ok) return;
    const imported: UserThemeView = {
      name: importResult.theme.name,
      kind: importResult.theme.kind,
      colors: { ...importResult.theme.colors },
    };
    setDraft((prev) => {
      const filtered = prev.themes.filter((t) => t.name.toLowerCase() !== imported.name.toLowerCase());
      return {
        ...prev,
        theme: imported.name,
        themes: [...filtered, imported],
      };
    });
    setImportText("");
    setMode({ kind: "main" });
  }, [importResult, mode.kind]);

  const handleFileChange = useCallback(async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const text = await file.text();
    setImportText(text);
    e.target.value = "";
  }, []);

  const focusTokenInput = useCallback((token: ColorToken) => {
    const el = dialogRef.current?.querySelector<HTMLInputElement>(`[data-token-input="${CSS.escape(token)}"]`);
    if (el) {
      el.scrollIntoView({ block: "nearest" });
      el.focus();
      el.select();
    }
  }, []);

  const onKeyDown = (e: KeyboardEvent) => {
    e.stopPropagation();

    if (e.key === "Escape") {
      e.preventDefault();
      if (mode.kind === "main") {
        cancelModal();
      } else {
        setMode({ kind: "main" });
      }
      return;
    }

    if (e.key === "Tab") {
      const focusables = getFocusableElements(dialogRef.current);
      if (focusables.length === 0) return;
      const first = focusables[0] as HTMLElement;
      const last = focusables[focusables.length - 1] as HTMLElement;
      const active = document.activeElement;
      if (e.shiftKey && (active === first || !dialogRef.current?.contains(active))) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && active === last) {
        e.preventDefault();
        first.focus();
      }
      return;
    }

    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      if (mode.kind === "main") {
        void handleSave();
      } else if (mode.kind === "edit" && editAudit?.valid) {
        applyEditedTheme();
      } else if (mode.kind === "import" && importResult?.ok) {
        commitImport();
      }
    }
  };

  const uiFontOptions = useMemo(
    () => normalizeSystemFonts(systemFonts, draft.ui_font),
    [systemFonts, draft.ui_font],
  );
  const monoFontOptions = useMemo(
    () => normalizeSystemFonts(systemFonts, draft.mono_font),
    [systemFonts, draft.mono_font],
  );

  const specimenStyle = useMemo(
    () =>
      ({
        "--font-ui": formatFontStack(draft.ui_font, "ui"),
        "--font-mono": formatFontStack(draft.mono_font, "mono"),
      }) as CSSProperties,
    [draft.ui_font, draft.mono_font],
  );

  const filteredGroups = useMemo(() => {
    const q = tokenFilter.trim().toLowerCase();
    if (!q) return TOKEN_GROUPS;
    return TOKEN_GROUPS.map((group) => ({
      ...group,
      tokens: group.tokens.filter(
        (t) => t.token.toLowerCase().includes(q) || t.role.toLowerCase().includes(q) || group.label.toLowerCase().includes(q),
      ),
    })).filter((g) => g.tokens.length > 0);
  }, [tokenFilter]);

  const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/i.test(navigator.platform);
  const modKey = isMac ? "⌘" : "Ctrl";

  return (
    <div className="appearance-backdrop">
      <section
        ref={dialogRef}
        className="appearance-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={onKeyDown}
      >
        <header className="appearance-header">
          <div className="appearance-header-left">
            {mode.kind !== "main" && (
              <button
                type="button"
                className="appearance-icon-button"
                aria-label="Back to appearance"
                onClick={() => setMode({ kind: "main" })}
              >
                <BackIcon />
              </button>
            )}
            <div>
              <h2 id={titleId} className="appearance-title">
                {mode.kind === "main"
                  ? "Appearance"
                  : mode.kind === "edit"
                    ? mode.originalName
                      ? `Edit ${mode.originalName}`
                      : "New custom theme"
                    : "Import theme JSON"}
              </h2>
              {mode.kind === "edit" && (
                <div className="appearance-subtitle">Changes preview live. Cancel discards unsaved edits.</div>
              )}
            </div>
          </div>
          <button
            ref={closeButtonRef}
            type="button"
            className="appearance-icon-button"
            aria-label="Close appearance settings"
            onClick={cancelModal}
          >
            <CloseIcon />
          </button>
        </header>

        <div className="appearance-body">
          {mode.kind === "main" && (
            <>
              {initialResolved.rejectedThemes.length > 0 && (
                <div className="appearance-banner error" role="alert">
                  <div className="appearance-banner-title">
                    {initialResolved.rejectedThemes.length === 1
                      ? "1 stored custom theme was rejected"
                      : `${initialResolved.rejectedThemes.length} stored custom themes were rejected`}
                  </div>
                  <ul className="appearance-problem-list">
                    {initialResolved.rejectedThemes.map((r, idx) => (
                      <li key={`${r.name}-${idx}`}>
                        {r.name}: {r.problems[0]}
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              <section className="appearance-section" aria-label="Themes">
                <div className="appearance-section-head">
                  <div>
                    <h3 className="appearance-section-title">Theme</h3>
                    <span className="appearance-section-meta">
                      Select a theme to preview live, or duplicate one to customize all 28 tokens.
                    </span>
                  </div>
                  <button
                    type="button"
                    className="button secondary"
                    onClick={() => {
                      setImportText("");
                      setMode({ kind: "import" });
                    }}
                  >
                    Import JSON
                  </button>
                </div>

                <h4 className="appearance-subsection-title">Built-in themes</h4>
                <div className="appearance-theme-grid">
                  {BUILT_IN_THEMES.map((theme) => {
                    const selected = draft.theme === theme.name;
                    return (
                      <div
                        key={theme.name}
                        className={selected ? "appearance-theme-card selected" : "appearance-theme-card"}
                        data-theme-card={theme.name}
                      >
                        <button
                          type="button"
                          className="appearance-theme-select"
                          aria-pressed={selected}
                          onClick={() => setDraft((prev) => ({ ...prev, theme: theme.name }))}
                        >
                          <ThemeMiniPreview theme={theme} />
                          <div className="appearance-theme-meta">
                            <span className="appearance-theme-name">
                              {selected && <CheckIcon className="appearance-theme-check" />}
                              <span>{theme.name}</span>
                            </span>
                            <span className="appearance-kind-badge">{theme.kind}</span>
                          </div>
                        </button>
                        <div className="appearance-theme-actions">
                          <button
                            type="button"
                            className="appearance-card-action"
                            aria-label={`Duplicate ${theme.name}`}
                            onClick={() => openDuplicate(theme)}
                          >
                            Duplicate
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>

                {draft.themes.length > 0 && (
                  <>
                    <h4 className="appearance-subsection-title">Custom themes</h4>
                    <div className="appearance-theme-grid">
                      {draft.themes.map((theme) => {
                        const selected = draft.theme === theme.name;
                        const asThemeFile: ThemeFile = {
                          name: theme.name,
                          kind: theme.kind === "light" ? "light" : "dark",
                          colors: theme.colors,
                        };
                        return (
                          <div
                            key={theme.name}
                            className={selected ? "appearance-theme-card selected" : "appearance-theme-card"}
                            data-theme-card={theme.name}
                          >
                            <button
                              type="button"
                              className="appearance-theme-select"
                              aria-pressed={selected}
                              onClick={() => setDraft((prev) => ({ ...prev, theme: theme.name }))}
                            >
                              <ThemeMiniPreview theme={theme} />
                              <div className="appearance-theme-meta">
                                <span className="appearance-theme-name">
                                  {selected && <CheckIcon className="appearance-theme-check" />}
                                  <span>{theme.name}</span>
                                </span>
                                <span className="appearance-kind-badge">{theme.kind}</span>
                              </div>
                            </button>
                            <div className="appearance-theme-actions">
                              <button
                                type="button"
                                className="appearance-card-action"
                                aria-label={`Duplicate ${theme.name}`}
                                onClick={() => openDuplicate(asThemeFile)}
                              >
                                Duplicate
                              </button>
                              <button
                                type="button"
                                className="appearance-card-action"
                                aria-label={`Edit ${theme.name}`}
                                onClick={() => openEdit(asThemeFile)}
                              >
                                Edit
                              </button>
                              <button
                                type="button"
                                className="appearance-card-action danger"
                                aria-label={`Delete ${theme.name}`}
                                onClick={() => deleteCustomTheme(theme.name)}
                              >
                                Delete
                              </button>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </>
                )}
              </section>

              <section className="appearance-section" aria-label="Typography">
                <div className="appearance-section-head">
                  <div>
                    <h3 className="appearance-section-title">Typography</h3>
                    <span className="appearance-section-meta">
                      Choose UI and monospace fonts independently from bundled Geist or installed system fonts.
                    </span>
                  </div>
                </div>

                <div className="appearance-fonts-grid">
                  <div className="appearance-font-field">
                    <div className="appearance-field-head">
                      <label htmlFor={`${baseId}-ui-font`} className="appearance-label">
                        UI font
                      </label>
                      {draft.ui_font !== null && (
                        <button
                          type="button"
                          className="appearance-card-action"
                          onClick={() => setDraft((prev) => ({ ...prev, ui_font: null }))}
                        >
                          Reset to Geist
                        </button>
                      )}
                    </div>
                    <select
                      id={`${baseId}-ui-font`}
                      className="appearance-select"
                      value={draft.ui_font ?? ""}
                      onChange={(e) =>
                        setDraft((prev) => ({
                          ...prev,
                          ui_font: e.target.value === "" ? null : e.target.value,
                        }))
                      }
                    >
                      <optgroup label="Bundled">
                        <option value="">Geist (bundled default)</option>
                      </optgroup>
                      {uiFontOptions.length > 0 && (
                        <optgroup label="Installed system fonts">
                          {uiFontOptions.map((font) => (
                            <option key={font} value={font}>
                              {font}
                            </option>
                          ))}
                        </optgroup>
                      )}
                    </select>
                  </div>

                  <div className="appearance-font-field">
                    <div className="appearance-field-head">
                      <label htmlFor={`${baseId}-mono-font`} className="appearance-label">
                        Mono font
                      </label>
                      {draft.mono_font !== null && (
                        <button
                          type="button"
                          className="appearance-card-action"
                          onClick={() => setDraft((prev) => ({ ...prev, mono_font: null }))}
                        >
                          Reset to Geist Mono
                        </button>
                      )}
                    </div>
                    <select
                      id={`${baseId}-mono-font`}
                      className="appearance-select"
                      value={draft.mono_font ?? ""}
                      onChange={(e) =>
                        setDraft((prev) => ({
                          ...prev,
                          mono_font: e.target.value === "" ? null : e.target.value,
                        }))
                      }
                    >
                      <optgroup label="Bundled">
                        <option value="">Geist Mono (bundled default)</option>
                      </optgroup>
                      {monoFontOptions.length > 0 && (
                        <optgroup label="Installed system fonts">
                          {monoFontOptions.map((font) => (
                            <option key={font} value={font}>
                              {font}
                            </option>
                          ))}
                        </optgroup>
                      )}
                    </select>
                  </div>
                </div>

                <div className="appearance-specimen" style={specimenStyle} aria-label="Font specimen">
                  <div className="appearance-specimen-row">
                    <span className="appearance-specimen-key">pard#142</span>
                    <span className="appearance-specimen-title">
                      Fix rate-limit backoff in sync scheduler
                    </span>
                  </div>
                  <span className="appearance-specimen-meta">14ms · a8f3c1e</span>
                </div>
              </section>
            </>
          )}

          {mode.kind === "edit" && editAudit && (
            <>
              <div className="appearance-editor-meta">
                <div className="appearance-input-group">
                  <label htmlFor={`${baseId}-theme-name`} className="appearance-label">
                    Theme name
                  </label>
                  <input
                    id={`${baseId}-theme-name`}
                    type="text"
                    className={
                      editAudit.problems.some((p) => p.kind === "meta" && p.message.startsWith("name:"))
                        ? "appearance-text-input invalid"
                        : "appearance-text-input"
                    }
                    value={mode.theme.name}
                    onChange={(e) =>
                      setMode((prev) =>
                        prev.kind === "edit"
                          ? { ...prev, theme: { ...prev.theme, name: e.target.value } }
                          : prev,
                      )
                    }
                  />
                </div>

                <div className="appearance-input-group">
                  <span className="appearance-label" id={`${baseId}-kind-label`}>
                    Mode
                  </span>
                  <div className="appearance-segmented" role="group" aria-labelledby={`${baseId}-kind-label`}>
                    <button
                      type="button"
                      className={mode.theme.kind === "dark" ? "appearance-segment active" : "appearance-segment"}
                      aria-pressed={mode.theme.kind === "dark"}
                      onClick={() =>
                        setMode((prev) =>
                          prev.kind === "edit" ? { ...prev, theme: { ...prev.theme, kind: "dark" } } : prev,
                        )
                      }
                    >
                      Dark
                    </button>
                    <button
                      type="button"
                      className={mode.theme.kind === "light" ? "appearance-segment active" : "appearance-segment"}
                      aria-pressed={mode.theme.kind === "light"}
                      onClick={() =>
                        setMode((prev) =>
                          prev.kind === "edit" ? { ...prev, theme: { ...prev.theme, kind: "light" } } : prev,
                        )
                      }
                    >
                      Light
                    </button>
                  </div>
                </div>

                <ThemeMiniPreview theme={mode.theme} fallback={mode.fallback} />
              </div>

              <div
                className={editAudit.valid ? "appearance-banner ok" : "appearance-banner error"}
                role={editAudit.valid ? "status" : "alert"}
              >
                <div className="appearance-banner-title">
                  {editAudit.valid ? (
                    <>
                      <CheckIcon />
                      <span>All 28 tokens valid and WCAG AA contrast checks pass.</span>
                    </>
                  ) : (
                    <span>
                      {editAudit.problems.length === 1
                        ? "1 validation issue must be fixed before applying"
                        : `${editAudit.problems.length} validation issues must be fixed before applying`}
                    </span>
                  )}
                </div>
                {!editAudit.valid && (
                  <ul className="appearance-problem-list">
                    {editAudit.problems.map((problem, idx) => (
                      <li key={`${problem.message}-${idx}`}>
                        {problem.token ? (
                          <button
                            type="button"
                            className="appearance-problem-link"
                            onClick={() => focusTokenInput(problem.token as ColorToken)}
                          >
                            {problem.message}
                          </button>
                        ) : (
                          problem.message
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </div>

              <div className="appearance-token-toolbar">
                <span className="appearance-section-meta">
                  Editing all {COLOR_TOKENS.length} semantic color tokens
                </span>
                <input
                  type="text"
                  className="appearance-text-input appearance-token-filter"
                  aria-label="Filter tokens"
                  placeholder="Filter tokens…"
                  value={tokenFilter}
                  onChange={(e) => setTokenFilter(e.target.value)}
                />
              </div>

              <div className="appearance-token-groups">
                {filteredGroups.map((group) => (
                  <div key={group.id} className="appearance-token-group">
                    <h3 className="appearance-section-title">{group.label}</h3>
                    <div className="appearance-token-grid">
                      {group.tokens.map(({ token, role }) => {
                        const rawVal = mode.theme.colors[token] ?? "";
                        const validHex = isValidHex(rawVal);
                        const swatchVal = validHex ? rawVal : (mode.fallback.colors[token] ?? DEFAULT_THEME.colors[token] ?? "");
                        const isInvalid = !validHex || invalidEditTokens.has(token);
                        return (
                          <div
                            key={token}
                            className={isInvalid ? "appearance-token-row invalid" : "appearance-token-row"}
                          >
                            <input
                              type="color"
                              className="appearance-swatch"
                              aria-label={`${token} color picker`}
                              value={swatchVal}
                              onChange={(e) => {
                                const nextHex = e.target.value.toUpperCase();
                                setMode((prev) =>
                                  prev.kind === "edit"
                                    ? {
                                        ...prev,
                                        theme: {
                                          ...prev.theme,
                                          colors: { ...prev.theme.colors, [token]: nextHex },
                                        },
                                      }
                                    : prev,
                                );
                              }}
                            />
                            <div className="appearance-token-info">
                              <span className="appearance-token-name">{token}</span>
                              <span className="appearance-token-role">{role}</span>
                            </div>
                            <input
                              type="text"
                              data-token-input={token}
                              className={isInvalid ? "appearance-hex-input invalid" : "appearance-hex-input"}
                              aria-label={`${token} hex value`}
                              aria-invalid={isInvalid || undefined}
                              value={rawVal}
                              maxLength={7}
                              onChange={(e) => {
                                const nextHex = e.target.value;
                                setMode((prev) =>
                                  prev.kind === "edit"
                                    ? {
                                        ...prev,
                                        theme: {
                                          ...prev.theme,
                                          colors: { ...prev.theme.colors, [token]: nextHex },
                                        },
                                      }
                                    : prev,
                                );
                              }}
                            />
                          </div>
                        );
                      })}
                    </div>
                  </div>
                ))}
                {filteredGroups.length === 0 && (
                  <span className="appearance-section-meta">
                    No tokens match “{tokenFilter.trim()}”. Clear the filter to see all 28 tokens.
                  </span>
                )}
              </div>
            </>
          )}

          {mode.kind === "import" && importResult && (
            <section className="appearance-section" aria-label="Import theme JSON">
              <div className="appearance-import-actions">
                <input
                  ref={fileInputRef}
                  type="file"
                  accept=".json,application/json"
                  className="appearance-file-input"
                  aria-label="Choose theme JSON file"
                  onChange={(e) => {
                    void handleFileChange(e);
                  }}
                />
                <button
                  type="button"
                  className="button secondary"
                  onClick={() => fileInputRef.current?.click()}
                >
                  Choose JSON file…
                </button>
                <span className="appearance-section-meta">
                  Requires name, kind (&quot;light&quot; or &quot;dark&quot;), all 28 #RRGGBB tokens, and WCAG AA contrast.
                </span>
              </div>

              <div className="appearance-input-group">
                <label htmlFor={`${baseId}-import-json`} className="appearance-label">
                  Theme JSON
                </label>
                <textarea
                  id={`${baseId}-import-json`}
                  className="appearance-json-area"
                  placeholder='{"name": "My Theme", "kind": "dark", "colors": { "bg/app": "...", ... }}'
                  value={importText}
                  onChange={(e) => setImportText(e.target.value)}
                />
              </div>

              {importText.trim().length > 0 && !importResult.ok && (
                <div className="appearance-banner error" role="alert">
                  <div className="appearance-banner-title">
                    {importResult.problems.length === 1
                      ? "1 problem found in theme JSON"
                      : `${importResult.problems.length} problems found in theme JSON`}
                  </div>
                  <ul className="appearance-problem-list">
                    {importResult.problems.map((problem, idx) => (
                      <li key={`${problem}-${idx}`}>{problem}</li>
                    ))}
                  </ul>
                </div>
              )}

              {importResult.ok && (
                <div className="appearance-import-preview" role="status">
                  <ThemeMiniPreview theme={importResult.theme} />
                  <div className="appearance-input-group">
                    <div className="appearance-theme-meta">
                      <span className="appearance-theme-name">
                        <CheckIcon className="appearance-theme-check" />
                        <span>{importResult.theme.name}</span>
                      </span>
                      <span className="appearance-kind-badge">{importResult.theme.kind}</span>
                    </div>
                    <span className="appearance-section-meta">
                      {draft.themes.some((t) => t.name.toLowerCase() === importResult.theme.name.toLowerCase())
                        ? "Valid theme. Importing will replace your existing custom theme with this name."
                        : "Valid theme. All 28 tokens present and WCAG AA contrast checks pass."}
                    </span>
                  </div>
                </div>
              )}
            </section>
          )}
        </div>

        <footer className="appearance-footer">
          <div className="appearance-footer-hints" aria-hidden="true">
            <span className="appearance-footer-hint">
              <kbd className="appearance-key">Esc</kbd> {mode.kind === "main" ? "cancel" : "back"}
            </span>
            <span className="appearance-footer-hint">
              <kbd className="appearance-key">{modKey}</kbd>
              <kbd className="appearance-key">Enter</kbd>{" "}
              {mode.kind === "main" ? "save" : mode.kind === "edit" ? "apply" : "import"}
            </span>
          </div>

          <div className="appearance-footer-buttons">
            {saveError && (
              <span className="appearance-save-error" role="alert">
                {saveError}
              </span>
            )}
            {mode.kind === "main" && (
              <>
                <button type="button" className="button tertiary" onClick={cancelModal} disabled={saving}>
                  Cancel
                </button>
                <button
                  type="button"
                  className="button primary"
                  onClick={() => {
                    void handleSave();
                  }}
                  disabled={saving}
                >
                  {saving ? "Saving…" : "Save"}
                </button>
              </>
            )}
            {mode.kind === "edit" && (
              <>
                <button type="button" className="button secondary" onClick={() => setMode({ kind: "main" })}>
                  Cancel
                </button>
                <button
                  type="button"
                  className="button primary"
                  disabled={!editAudit?.valid}
                  onClick={applyEditedTheme}
                >
                  Apply theme
                </button>
              </>
            )}
            {mode.kind === "import" && (
              <>
                <button type="button" className="button tertiary" onClick={() => setMode({ kind: "main" })}>
                  Cancel
                </button>
                <button
                  type="button"
                  className="button primary"
                  disabled={!importResult?.ok}
                  onClick={commitImport}
                >
                  Import theme
                </button>
              </>
            )}
          </div>
        </footer>
      </section>
    </div>
  );
}

/** Miniature app preview rendered purely from the theme's own semantic token variables. */
function ThemeMiniPreview({ theme, fallback }: { theme: Pick<UserThemeView, "colors">; fallback?: ThemeFile }) {
  const vars = useMemo(() => themeToCssVars(theme, fallback) as CSSProperties, [theme, fallback]);
  return (
    <div className="appearance-mini" style={vars} aria-hidden="true">
      <div className="appearance-mini-sidebar">
        <span className="appearance-mini-brand" />
        <span className="appearance-mini-nav active" />
        <span className="appearance-mini-nav" />
        <span className="appearance-mini-nav" />
      </div>
      <div className="appearance-mini-main">
        <div className="appearance-mini-head">
          <span className="appearance-mini-title" />
          <span className="appearance-mini-cta">New</span>
        </div>
        <div className="appearance-mini-row selected">
          <span className="appearance-mini-dot progress" />
          <span className="appearance-mini-key" />
          <span className="appearance-mini-bar" />
          <span className="appearance-mini-check" />
        </div>
        <div className="appearance-mini-row">
          <span className="appearance-mini-dot urgent" />
          <span className="appearance-mini-key" />
          <span className="appearance-mini-bar short" />
          <span className="appearance-mini-check high" />
        </div>
        <div className="appearance-mini-row">
          <span className="appearance-mini-dot done" />
          <span className="appearance-mini-key" />
          <span className="appearance-mini-bar" />
        </div>
      </div>
    </div>
  );
}

function CloseIcon() {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M4 4l8 8M12 4l-8 8" />
    </svg>
  );
}

function BackIcon() {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M12.5 8H3.75M7.25 4.5 3.75 8l3.5 3.5" />
    </svg>
  );
}

function CheckIcon({ className }: { className?: string }) {
  return (
    <svg
      className={className}
      width="14"
      height="14"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M3.5 8.5 6.5 11.5 12.5 4.5" />
    </svg>
  );
}
