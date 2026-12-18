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
  type RefObject,
} from "react";
import { flushSync } from "react-dom";
import { fontPaints } from "../themes/font-paints.ts";
import { BackArrowIcon, CheckMarkIcon } from "../icons/GitHubIcons.tsx";
import { CloseIcon } from "../icons/NavIcons.tsx";
import { ALPHA_TOKENS, BUILT_IN_THEMES, COLOR_TOKENS, DEFAULT_THEME, type ColorToken, type ThemeFile } from "../themes/tokens.ts";
import { isValidColor } from "../themes/contrast.ts";
import {
  TOKEN_GROUPS,
  applyAppearance,
  applyLiveThemePreview,
  auditUserTheme,
  formatFontStack,
  normalizeSystemFonts,
  parseThemeJson,
  resolveAppearance,
  themeToCssVars,
  uniqueThemeName,
  type AppearanceView,
  type CustomTheme,
  type UserThemeView,
} from "../themes/appearance.ts";
import {
  colorAsHex,
  duplicateDraft,
  editDraft,
  newDraft,
  reattach,
  savedTheme,
  setColor,
  setInputs,
  setKind,
  type ThemeDraft,
} from "../themes/generator-editor.ts";
import { useDialogPresence } from "./use-dialog-presence.ts";
import "./Appearance.css";
import { Select } from "./Select.tsx";
import type { SelectGroup } from "./select-menu.ts";
import { KeyHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { pressed } from "../shortcuts/registry.ts";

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
  | { kind: "edit"; originalName: string | null; fallback: ThemeFile; draft: ThemeDraft; advanced: boolean }
  | { kind: "import" };

const FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]):not([type="hidden"]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** The bundled choices of each font menu; the empty value is the default. */
const BUNDLED_UI_FONTS = [
  { value: "", label: "Inter (bundled default)" },
  { value: "Geist Variable", label: "Geist" },
];
const BUNDLED_MONO_FONTS = [{ value: "", label: "Geist Mono (bundled default)" }];

/** A font menu: the bundled fonts, then the installed ones. */
function fontChoices(bundled: SelectGroup["options"], systemFonts: readonly string[]): SelectGroup[] {
  const installed = systemFonts.filter((font) => !bundled.some((option) => option.value === font));
  const groups = [{ label: "Bundled", options: bundled }];
  if (installed.length === 0) return groups;
  return [...groups, { label: "Installed system fonts", options: installed.map((font) => ({ value: font, label: font })) }];
}

function getFocusableElements(container: HTMLElement | null): HTMLElement[] {
  if (!container) return [];
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    // A closed Advanced section is `inert`: its fields take no focus.
    (el) => (el.offsetParent !== null || el === document.activeElement) && !el.closest("[inert]"),
  );
}

/**
 * Appearance settings modal (ADR-0009, docs/design.md).
 * Lets users pick among the built-in themes, make a theme with the generator or edit every
 * semantic token with live preview and safe cancel, import validated theme JSON, and choose UI
 * and mono fonts independently from the bundled fonts or installed system fonts.
 */
export function Appearance({ open, ...props }: AppearanceProps) {
  const dialogRef = useRef<HTMLElement>(null);
  const { present, opening } = useDialogPresence(open, dialogRef);
  if (!present) return null;
  return <OpenAppearance key={opening} open={open} dialogRef={dialogRef} {...props} />;
}

function OpenAppearance({
  open,
  dialogRef,
  appearance,
  systemFonts,
  onSave,
  onClose,
  returnFocusTo,
}: AppearanceProps & { dialogRef: RefObject<HTMLElement | null> }) {
  // Snapshot the persisted appearance at open so Cancel/Esc/unmount always reverts cleanly.
  const [initialAppearance] = useState<AppearanceView>(() => appearance);
  const committedRef = useRef(false);

  const initialResolved = useMemo(() => resolveAppearance(initialAppearance), [initialAppearance]);
  const [draft, setDraft] = useState<AppearanceView>(() => ({
    theme: initialResolved.theme.name,
    ui_font: initialAppearance.ui_font,
    mono_font: initialAppearance.mono_font,
    themes: initialResolved.validUserThemes.map((t) => ({ ...t, colors: { ...t.colors } })),
  }));

  const [mode, setMode] = useState<ModalMode>({ kind: "main" });
  const [tokenFilter, setTokenFilter] = useState("");
  const [importText, setImportText] = useState("");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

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
  }, [dialogRef, returnFocusTo]);

  const restoreFocus = useCallback(() => {
    const target = returnFocusTo !== undefined ? returnFocusTo : capturedFocusRef.current;
    if (target && target.isConnected) {
      target.focus();
    }
  }, [returnFocusTo]);

  // Live preview: reflect draft or in-progress theme edits immediately on documentElement.
  useEffect(() => {
    if (mode.kind === "edit") {
      applyLiveThemePreview(mode.draft, { ui_font: draft.ui_font, mono_font: draft.mono_font }, mode.fallback);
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
    if (!open) return;
    const onMouseDown = (e: MouseEvent) => {
      if (e.target instanceof Node && !dialogRef.current?.contains(e.target)) {
        cancelModal();
      }
    };
    window.addEventListener("mousedown", onMouseDown);
    return () => window.removeEventListener("mousedown", onMouseDown);
  }, [cancelModal, dialogRef, open]);

  // A chosen font that does not paint in this window would show the next face of the stack instead
  // of the one picked: say so, and do not save it.
  const [missingFonts, setMissingFonts] = useState<readonly string[]>([]);
  useEffect(() => {
    let current = true;
    const chosen = [draft.ui_font, draft.mono_font].filter((font): font is string => font !== null);
    void Promise.all(chosen.map(async (font) => ((await fontPaints(font)) ? null : font))).then((results) => {
      if (current) setMissingFonts(results.filter((font): font is string => font !== null));
    });
    return () => {
      current = false;
    };
  }, [draft.ui_font, draft.mono_font]);
  const fontMissing = (font: string | null) => font !== null && missingFonts.includes(font);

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

  const openEditor = useCallback((originalName: string | null, fallback: CustomTheme, themeDraft: ThemeDraft) => {
    setTokenFilter("");
    setMode({ kind: "edit", originalName, fallback, draft: themeDraft, advanced: false });
  }, []);

  const openDuplicate = useCallback(
    (source: CustomTheme) => {
      const name = uniqueThemeName(`${source.name} Copy`, existingCustomNames);
      openEditor(null, source, duplicateDraft(source, name));
    },
    [existingCustomNames, openEditor],
  );

  const openNew = () => {
    const current = initialResolved.theme;
    const kind = [...BUILT_IN_THEMES, ...draft.themes].find((t) => t.name === draft.theme)?.kind ?? current.kind;
    openEditor(null, current, newDraft(uniqueThemeName("New theme", existingCustomNames), kind === "light" ? "light" : "dark"));
  };

  const openEdit = useCallback(
    (theme: CustomTheme) => openEditor(theme.name, theme, editDraft(theme)),
    [openEditor],
  );

  /** Applies one of generator-editor.ts's changes to the theme being edited. */
  const change = useCallback((edit: (themeDraft: ThemeDraft) => ThemeDraft) => {
    setMode((prev) => (prev.kind === "edit" ? { ...prev, draft: edit(prev.draft) } : prev));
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
    const { name, kind, colors } = mode.draft;
    const base = auditUserTheme({ name, kind, colors });
    const trimmed = mode.draft.name.trim();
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
    const nextTheme = savedTheme(mode.draft);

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

  const focusTokenInput = useCallback(
    (token: ColorToken) => {
      // The field may be inside a closed Advanced section: open it before focusing.
      flushSync(() => setMode((prev) => (prev.kind === "edit" ? { ...prev, advanced: true } : prev)));
      const el = dialogRef.current?.querySelector<HTMLInputElement>(`[data-token-input="${CSS.escape(token)}"]`);
      if (el) {
        el.scrollIntoView({ block: "nearest" });
        el.focus();
        el.select();
      }
    },
    [dialogRef],
  );

  const onKeyDown = (e: KeyboardEvent) => {
    e.stopPropagation();

    if (pressed(e, "dialog.cancel")) {
      e.preventDefault();
      if (mode.kind === "main") {
        cancelModal();
      } else {
        setMode({ kind: "main" });
      }
      return;
    }

    if (pressed(e, "dialog.next", "dialog.previous")) {
      const backwards = pressed(e, "dialog.previous");
      const focusables = getFocusableElements(dialogRef.current);
      if (focusables.length === 0) return;
      const first = focusables[0] as HTMLElement;
      const last = focusables[focusables.length - 1] as HTMLElement;
      const active = document.activeElement;
      if (backwards && (active === first || !dialogRef.current?.contains(active))) {
        e.preventDefault();
        last.focus();
      } else if (!backwards && active === last) {
        e.preventDefault();
        first.focus();
      }
      return;
    }

    if (pressed(e, "appearance.save")) {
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

  return (
    <div className="appearance-layer" data-state={open ? "open" : "closed"}>
      <div className="appearance-scrim scrim" data-state={open ? "open" : "closed"} />
      <section
        ref={dialogRef}
        className="appearance-dialog dialog"
        data-state={open ? "open" : "closed"}
        inert={!open}
        aria-hidden={!open || undefined}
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
                className="appearance-icon-button hoverable"
                aria-label="Back to appearance"
                onClick={() => setMode({ kind: "main" })}
              >
                <BackArrowIcon />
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
            className="appearance-icon-button hoverable"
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
                      Select a theme to preview live, make a new one, or duplicate one to customize it.
                    </span>
                  </div>
                  <div className="appearance-section-actions">
                    <button type="button" className="button secondary" onClick={openNew}>
                      New theme
                    </button>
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
                          className="appearance-theme-select hoverable"
                          aria-pressed={selected}
                          onClick={() => setDraft((prev) => ({ ...prev, theme: theme.name }))}
                        >
                          <ThemeMiniPreview theme={theme} />
                          <div className="appearance-theme-meta">
                            <span className="appearance-theme-name">
                              {selected && <CheckMarkIcon className="appearance-theme-check" />}
                              <span>{theme.name}</span>
                            </span>
                            <span className="appearance-kind-badge">{theme.kind}</span>
                          </div>
                        </button>
                        <div className="appearance-theme-actions">
                          <button
                            type="button"
                            className="appearance-card-action hoverable"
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
                        const asThemeFile: CustomTheme = {
                          ...theme,
                          kind: theme.kind === "light" ? "light" : "dark",
                          generator: theme.generator ?? undefined,
                        };
                        return (
                          <div
                            key={theme.name}
                            className={selected ? "appearance-theme-card selected" : "appearance-theme-card"}
                            data-theme-card={theme.name}
                          >
                            <button
                              type="button"
                              className="appearance-theme-select hoverable"
                              aria-pressed={selected}
                              onClick={() => setDraft((prev) => ({ ...prev, theme: theme.name }))}
                            >
                              <ThemeMiniPreview theme={theme} />
                              <div className="appearance-theme-meta">
                                <span className="appearance-theme-name">
                                  {selected && <CheckMarkIcon className="appearance-theme-check" />}
                                  <span>{theme.name}</span>
                                </span>
                                <span className="appearance-kind-badge">{theme.kind}</span>
                              </div>
                            </button>
                            <div className="appearance-theme-actions">
                              <button
                                type="button"
                                className="appearance-card-action hoverable"
                                aria-label={`Duplicate ${theme.name}`}
                                onClick={() => openDuplicate(asThemeFile)}
                              >
                                Duplicate
                              </button>
                              <button
                                type="button"
                                className="appearance-card-action hoverable"
                                aria-label={`Edit ${theme.name}`}
                                onClick={() => openEdit(asThemeFile)}
                              >
                                Edit
                              </button>
                              <button
                                type="button"
                                className="appearance-card-action danger hoverable"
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
                      Choose UI and monospace fonts independently from bundled or installed system fonts.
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
                          className="appearance-card-action hoverable"
                          onClick={() => setDraft((prev) => ({ ...prev, ui_font: null }))}
                        >
                          Reset to Inter
                        </button>
                      )}
                    </div>
                    <Select
                      id={`${baseId}-ui-font`}
                      className="appearance-select"
                      value={draft.ui_font ?? ""}
                      onChange={(value) => setDraft((prev) => ({ ...prev, ui_font: value === "" ? null : value }))}
                      options={fontChoices(BUNDLED_UI_FONTS, uiFontOptions)}
                    />
                    {fontMissing(draft.ui_font) && (
                      <p className="problem appearance-font-problem" role="alert">
                        {draft.ui_font} does not paint in this window. Pick another font or reset to the default.
                      </p>
                    )}
                  </div>

                  <div className="appearance-font-field">
                    <div className="appearance-field-head">
                      <label htmlFor={`${baseId}-mono-font`} className="appearance-label">
                        Mono font
                      </label>
                      {draft.mono_font !== null && (
                        <button
                          type="button"
                          className="appearance-card-action hoverable"
                          onClick={() => setDraft((prev) => ({ ...prev, mono_font: null }))}
                        >
                          Reset to Geist Mono
                        </button>
                      )}
                    </div>
                    <Select
                      id={`${baseId}-mono-font`}
                      className="appearance-select"
                      value={draft.mono_font ?? ""}
                      onChange={(value) => setDraft((prev) => ({ ...prev, mono_font: value === "" ? null : value }))}
                      options={fontChoices(BUNDLED_MONO_FONTS, monoFontOptions)}
                    />
                    {fontMissing(draft.mono_font) && (
                      <p className="problem appearance-font-problem" role="alert">
                        {draft.mono_font} does not paint in this window. Pick another font or reset to the default.
                      </p>
                    )}
                  </div>
                </div>

                <div className="appearance-specimen" style={specimenStyle} aria-label="Font specimen">
                  <div className="appearance-specimen-row">
                    <span className="appearance-specimen-key id">pard#142</span>
                    <span className="appearance-specimen-title">
                      Fix rate-limit backoff in sync scheduler
                    </span>
                  </div>
                  <span className="appearance-specimen-meta">
                    14ms · <span className="sha">a8f3c1e</span>
                  </span>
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
                    value={mode.draft.name}
                    onChange={(e) => {
                      const name = e.target.value;
                      change((themeDraft) => ({ ...themeDraft, name }));
                    }}
                  />
                </div>

                <div className="appearance-input-group">
                  <span className="appearance-label" id={`${baseId}-kind-label`}>
                    Mode
                  </span>
                  <div className="appearance-segmented" role="group" aria-labelledby={`${baseId}-kind-label`}>
                    {(["dark", "light"] as const).map((kind) => (
                      <button
                        key={kind}
                        type="button"
                        className={mode.draft.kind === kind ? "appearance-segment active" : "appearance-segment"}
                        aria-pressed={mode.draft.kind === kind}
                        onClick={() => change((themeDraft) => setKind(themeDraft, kind))}
                      >
                        {kind === "dark" ? "Dark" : "Light"}
                      </button>
                    ))}
                  </div>
                </div>

                <ThemeMiniPreview theme={mode.draft} fallback={mode.fallback} />
              </div>

              <div
                className={editAudit.valid ? "appearance-banner ok" : "appearance-banner error"}
                role={editAudit.valid ? "status" : "alert"}
              >
                <div className="appearance-banner-title">
                  {editAudit.valid ? (
                    <>
                      <CheckMarkIcon />
                      <span>All {COLOR_TOKENS.length} tokens valid and WCAG AA contrast checks pass.</span>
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

              {mode.draft.generator && (
                <>
                  <section className="appearance-section" aria-label="Generator">
                    <div className="appearance-generator-grid">
                      <ColorInputField
                        label="Base color"
                        value={colorAsHex(mode.draft.generator.base)}
                        disabled={mode.draft.detached}
                        onPick={(base) => change((themeDraft) => setInputs(themeDraft, { base }))}
                      />
                      <ColorInputField
                        label="Accent color"
                        value={colorAsHex(mode.draft.generator.accent)}
                        disabled={mode.draft.detached}
                        onPick={(accent) => change((themeDraft) => setInputs(themeDraft, { accent }))}
                      />
                      <div className="appearance-input-group">
                        <label htmlFor={`${baseId}-contrast`} className="appearance-label">
                          Contrast <span className="appearance-contrast-value num">{mode.draft.generator.contrast}</span>
                        </label>
                        <input
                          id={`${baseId}-contrast`}
                          type="range"
                          className="appearance-range"
                          min={0}
                          max={100}
                          step={1}
                          disabled={mode.draft.detached}
                          value={mode.draft.generator.contrast}
                          onChange={(e) => {
                            const contrast = Number(e.target.value);
                            change((themeDraft) => setInputs(themeDraft, { contrast }));
                          }}
                        />
                      </div>
                    </div>
                    {mode.draft.detached ? (
                      <div className="appearance-detached" role="status">
                        <span>
                          You edited a color by hand, so this theme is detached from the generator: saving drops its
                          base, accent and contrast.
                        </span>
                        <button type="button" className="button secondary" onClick={() => change(reattach)}>
                          Use the generator again
                        </button>
                      </div>
                    ) : (
                      <span className="appearance-section-meta">
                        The base is kept very dark or very light and near neutral, so text stays readable.
                      </span>
                    )}
                  </section>

                  <button
                    type="button"
                    className="appearance-card-action appearance-advanced hoverable"
                    aria-expanded={mode.advanced}
                    onClick={() => setMode({ ...mode, advanced: !mode.advanced })}
                  >
                    Advanced
                  </button>
                </>
              )}

              <div className="collapse" data-state={mode.draft.generator === null || mode.advanced ? "open" : "closed"}>
                <div className="appearance-tokens" inert={mode.draft.generator !== null && !mode.advanced}>
                  <TokenEditor
                    draft={mode.draft}
                    fallback={mode.fallback}
                    invalid={invalidEditTokens}
                    filter={tokenFilter}
                    onFilter={setTokenFilter}
                    onColor={(token, value) => change((themeDraft) => setColor(themeDraft, token, value))}
                  />
                </div>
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
                  Requires name, kind (&quot;light&quot; or &quot;dark&quot;), all {COLOR_TOKENS.length} hex color tokens, and WCAG AA contrast.
                </span>
              </div>

              <div className="appearance-input-group">
                <label htmlFor={`${baseId}-import-json`} className="appearance-label">
                  Theme JSON
                </label>
                {/* eslint-disable-next-line pard/markdown-editor -- a theme is JSON, not Markdown the user writes */}
                <textarea
                  id={`${baseId}-import-json`}
                  className="appearance-json-area code-block"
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
                        <CheckMarkIcon className="appearance-theme-check" />
                        <span>{importResult.theme.name}</span>
                      </span>
                      <span className="appearance-kind-badge">{importResult.theme.kind}</span>
                    </div>
                    <span className="appearance-section-meta">
                      {draft.themes.some((t) => t.name.toLowerCase() === importResult.theme.name.toLowerCase())
                        ? "Valid theme. Importing will replace your existing custom theme with this name."
                        : `Valid theme. All ${COLOR_TOKENS.length} tokens present and WCAG AA contrast checks pass.`}
                    </span>
                  </div>
                </div>
              )}
            </section>
          )}
        </div>

        <footer className="appearance-footer">
          <div className="appearance-footer-hints" aria-hidden="true">
            <KeyHints
              hints={[
                hint(mode.kind === "main" ? "cancel" : "back", "dialog.cancel"),
                hint(mode.kind === "main" ? "save" : mode.kind === "edit" ? "apply" : "import", "appearance.save"),
              ]}
              className="appearance-footer-hint"
              chipClassName="key"
            />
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
                  disabled={saving || missingFonts.length > 0}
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

/** One generator color: the OS picker and the same value as `#RRGGBB`, typed. */
function ColorInputField({
  label,
  value,
  disabled,
  onPick,
}: {
  label: string;
  value: string;
  disabled: boolean;
  onPick: (hex: string) => void;
}) {
  // The typed text may be half written; it follows the value when a control changes that.
  const [typed, setTyped] = useState({ value, text: value });
  if (typed.value !== value) setTyped({ value, text: value });
  const valid = /^#[0-9a-f]{6}$/i.test(typed.text);
  return (
    <div className="appearance-input-group">
      <span className="appearance-label">{label}</span>
      <div className="appearance-color-field">
        <input
          type="color"
          className="appearance-swatch"
          aria-label={`${label} picker`}
          disabled={disabled}
          value={value}
          onChange={(e) => onPick(e.target.value.toUpperCase())}
        />
        <input
          type="text"
          className={valid ? "appearance-hex-input code" : "appearance-hex-input code invalid"}
          aria-label={`${label} hex value`}
          aria-invalid={!valid || undefined}
          disabled={disabled}
          maxLength={7}
          value={typed.text}
          onChange={(e) => {
            const text = e.target.value;
            setTyped({ value, text });
            if (/^#[0-9a-f]{6}$/i.test(text)) onPick(text.toUpperCase());
          }}
          onBlur={() => setTyped({ value, text: value })}
        />
      </div>
    </div>
  );
}

/** The color by color editor: every semantic token, grouped, with its picker and hex value. */
function TokenEditor({
  draft,
  fallback,
  invalid,
  filter,
  onFilter,
  onColor,
}: {
  draft: ThemeDraft;
  fallback: ThemeFile;
  invalid: ReadonlySet<ColorToken>;
  filter: string;
  onFilter: (filter: string) => void;
  onColor: (token: ColorToken, value: string) => void;
}) {
  const groups = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return TOKEN_GROUPS;
    return TOKEN_GROUPS.map((group) => ({
      ...group,
      tokens: group.tokens.filter(
        (t) => t.token.toLowerCase().includes(q) || t.role.toLowerCase().includes(q) || group.label.toLowerCase().includes(q),
      ),
    })).filter((g) => g.tokens.length > 0);
  }, [filter]);

  return (
    <>
      <div className="appearance-token-toolbar">
        <span className="appearance-section-meta">Editing all {COLOR_TOKENS.length} semantic color tokens</span>
        <input
          type="text"
          className="appearance-text-input appearance-token-filter"
          aria-label="Filter tokens"
          placeholder="Filter tokens…"
          value={filter}
          onChange={(e) => onFilter(e.target.value)}
        />
      </div>

      <div className="appearance-token-groups">
        {groups.map((group) => (
          <div key={group.id} className="appearance-token-group">
            <h3 className="appearance-section-title">{group.label}</h3>
            <div className="appearance-token-grid">
              {group.tokens.map(({ token, role }) => {
                const rawVal = draft.colors[token] ?? "";
                const validHex = isValidColor(token, rawVal);
                const alpha = ALPHA_TOKENS.has(token);
                const swatchVal = validHex ? rawVal : (fallback.colors[token] ?? DEFAULT_THEME.colors[token] ?? "");
                const isInvalid = !validHex || invalid.has(token);
                return (
                  <div key={token} className="appearance-token-row">
                    <input
                      type="color"
                      className="appearance-swatch"
                      aria-label={`${token} color picker`}
                      value={swatchVal.slice(0, 7)}
                      // The OS picker has no alpha: keep the one the value had.
                      onChange={(e) =>
                        onColor(token, (e.target.value + (alpha ? swatchVal.slice(7) : "")).toUpperCase())
                      }
                    />
                    <div className="appearance-token-info">
                      <span className="appearance-token-name code">{token}</span>
                      <span className="appearance-token-role">{role}</span>
                    </div>
                    <input
                      type="text"
                      data-token-input={token}
                      className={isInvalid ? "appearance-hex-input code invalid" : "appearance-hex-input code"}
                      aria-label={`${token} hex value`}
                      aria-invalid={isInvalid || undefined}
                      value={rawVal}
                      maxLength={alpha ? 9 : 7}
                      onChange={(e) => onColor(token, e.target.value)}
                    />
                  </div>
                );
              })}
            </div>
          </div>
        ))}
        {groups.length === 0 && (
          <span className="appearance-section-meta">
            No tokens match “{filter.trim()}”. Clear the filter to see all {COLOR_TOKENS.length} tokens.
          </span>
        )}
      </div>
    </>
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
          <span className="appearance-mini-cta" />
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
