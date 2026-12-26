import { useState, type KeyboardEvent, type RefObject } from "react";
import { useI18n } from "../i18n";
import { sourceLabel, sourceOf } from "../media/adapter";
import { forgetSearch, forgetSearches } from "../recentSearches";
import type { Suggestion } from "../suggestions";
import type { VideoItem } from "../types";
import { ClockPlayIcon, CloseIcon, HistoryIcon, SearchIcon } from "./Icons";

const ICONS = { recent: HistoryIcon, online: SearchIcon, video: ClockPlayIcon };

/** The search box and what it suggests: Up and Down go through the list,
 * Enter takes one or searches for what was typed, Escape closes it. */
export function SearchBox({
  query,
  onQueryChange,
  onClearResults,
  onSearch,
  onOpenVideo,
  open,
  onOpen,
  suggestions,
  inputRef,
  searchesOnline,
}: {
  query: string;
  onQueryChange: (q: string) => void;
  /** Drops the online results, and a search still running. */
  onClearResults: () => void;
  /** Searches for `q`, or for the query when left out. */
  onSearch: (q?: string) => void;
  onOpenVideo: (video: VideoItem) => void;
  /** Whether the suggestions may show. */
  open: boolean;
  onOpen: (open: boolean) => void;
  suggestions: Suggestion[];
  inputRef: RefObject<HTMLInputElement | null>;
  /** Whether an extension is on, so the box offers to search online. */
  searchesOnline: boolean;
}) {
  const { t } = useI18n();
  // By key: the list may change under it while the sources answer.
  const [chosen, setChosen] = useState<string | null>(null);
  const at = suggestions.findIndex((s) => s.key === chosen);
  const listed = open && suggestions.length > 0;

  const show = (on: boolean) => {
    setChosen(null);
    onOpen(on);
  };
  const take = (s: Suggestion) => {
    show(false);
    if (s.kind === "video") {
      onOpenVideo(s.video);
      return;
    }
    onQueryChange(s.text);
    onSearch(s.text);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    // A key that ends typing with an input method is not for the list yet.
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Enter") {
      if (listed && at >= 0) take(suggestions[at]);
      else onSearch();
    } else if (e.key === "Escape" && listed) {
      show(false);
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!listed) {
        show(true);
        return;
      }
      // Past either end is the box itself, with nothing chosen.
      const places = suggestions.length + 1;
      const next = (at + 1 + (e.key === "ArrowDown" ? 1 : places - 1)) % places;
      setChosen(next === 0 ? null : suggestions[next - 1].key);
    }
  };

  return (
    <div className="search-box" data-tour="search">
      <SearchIcon size={16} className="search-icon" />
      <input
        ref={inputRef}
        value={query}
        role="combobox"
        aria-expanded={listed}
        aria-controls="search-suggest"
        aria-autocomplete="list"
        aria-activedescendant={listed && at >= 0 ? `search-suggest-${at}` : undefined}
        onFocus={() => show(true)}
        onClick={() => !open && show(true)}
        onBlur={() => show(false)}
        onChange={(e) => {
          const v = e.target.value;
          onQueryChange(v);
          show(true);
          if (!v.trim()) onClearResults();
        }}
        onKeyDown={onKeyDown}
        placeholder={searchesOnline ? t("topbar.searchOnlinePlaceholder") : t("topbar.searchPlaceholder")}
      />
      {listed && (
        // Pressing in the list must not take the focus from the box.
        <div className="search-suggest" onMouseDown={(e) => e.preventDefault()}>
          <div id="search-suggest" role="listbox" aria-label={t("topbar.suggestions")}>
            {suggestions.map((s, i) => {
              const Icon = ICONS[s.kind];
              return (
                <div
                  key={s.key}
                  id={`search-suggest-${i}`}
                  role="option"
                  aria-selected={i === at}
                  className={`search-suggest-item${i === at ? " chosen" : ""}`}
                  onClick={() => take(s)}
                >
                  <Icon size={14} />
                  <span className="search-suggest-text" title={s.text}>{s.text}</span>
                  {s.kind === "video" && (
                    <span className="search-suggest-from">{sourceLabel(sourceOf(s.video))}</span>
                  )}
                  {s.kind === "recent" && (
                    <button
                      className="search-suggest-forget"
                      tabIndex={-1}
                      title={t("topbar.forgetSearch")}
                      onClick={(e) => {
                        e.stopPropagation();
                        forgetSearch(s.text);
                      }}
                    >
                      <CloseIcon size={12} />
                    </button>
                  )}
                </div>
              );
            })}
          </div>
          {!query.trim() && (
            <button className="search-suggest-clear" tabIndex={-1} onClick={forgetSearches}>
              {t("topbar.forgetSearches")}
            </button>
          )}
        </div>
      )}
      {query && (
        <button
          className="search-clear"
          onClick={() => {
            onClearResults();
            onQueryChange("");
            inputRef.current?.focus();
          }}
          title={t("topbar.clearSearch")}
        >
          <CloseIcon size={14} />
        </button>
      )}
    </div>
  );
}
