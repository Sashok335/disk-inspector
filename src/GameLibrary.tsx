import { ArrowUpRight, FolderOpen, Gamepad2, RefreshCw, Search } from "lucide-react";
import { useEffect, useState } from "react";
import { api, demoLibrary, desktop, driveLabel, size, type LibraryGame } from "./data";

const launcherName: Record<LibraryGame["launcher"], string> = {
  steam: "Steam", epic: "Epic Games", minecraft: "Minecraft", hoyo: "HoYoPlay",
  riot: "Riot Games", "battle-net": "Battle.net",
};
const gameBytes = (game: LibraryGame) => game.report?.bytes ?? game.reportedBytes;

export function GameLibrary({ onInspect, scanBusy, revision }: {
  onInspect: (game: LibraryGame) => void;
  scanBusy: boolean;
  revision: number | undefined;
}) {
  const [games, setGames] = useState<LibraryGame[]>(desktop ? [] : demoLibrary);
  const [query, setQuery] = useState("");
  const [source, setSource] = useState<LibraryGame["launcher"] | "all">("all");
  const [request, setRequest] = useState(0);
  const [loaded, setLoaded] = useState<{ key: string; error?: string } | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const key = `${revision}:${request}`;
  const busy = desktop && loaded?.key !== key;

  useEffect(() => {
    if (!desktop) return;
    let active = true;
    void api.games().then((items) => {
      if (active) { setGames(items); setLoaded({ key }); }
    }).catch((error: unknown) => { if (active) setLoaded({ key, error: String(error) }); });
    return () => { active = false; };
  }, [key]);

  const items = games.filter((game) => (source === "all" || game.launcher === source)
    && game.name.toLowerCase().includes(query.trim().toLowerCase()))
    .sort((a, b) => (gameBytes(b) ?? -1) - (gameBytes(a) ?? -1) || a.name.localeCompare(b.name));
  const largest = items.reduce((maximum, game) => Math.max(maximum, gameBytes(game) ?? 0), 0);

  async function open(game: LibraryGame, launcher: boolean) {
    setActionError(null);
    if (!desktop) { setActionError("Открытие папки и лаунчера доступно в приложении Windows."); return; }
    try { await api.openGame(game.id, launcher); }
    catch (error) { setActionError(String(error)); }
  }

  return (
    <main className="main tools-main">
      <div className="page-heading"><div><h1>Игровые библиотеки</h1><p>Установленные игры и папки игровых данных</p></div></div>
      {(actionError || loaded?.error) && <p className="notice" role="status">{actionError || loaded?.error}</p>}
      <section className="panel game-catalog" aria-busy={busy}>
        <div className="tool-toolbar">
          <label className="search tool-search"><Search size={16} aria-hidden="true" />
            <input type="search" aria-label="Найти игру" placeholder="Название игры" value={query} onChange={(event) => setQuery(event.target.value)} />
          </label>
          <label className="sort-select"><span className="sr-only">Лаунчер</span>
            <select value={source} onChange={(event) => setSource(event.target.value as typeof source)}>
              <option value="all">Все источники</option>
              {Object.entries(launcherName).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
            </select>
          </label>
          {desktop && <button type="button" className="icon-button" aria-label="Обновить список игр" disabled={busy}
            onClick={() => { setActionError(null); setRequest((value) => value + 1); }}><RefreshCw size={17} /></button>}
        </div>
        {busy && <p className="tool-empty quiet" role="status">Читаю игровые библиотеки…</p>}
        {!busy && !items.length && <p className="tool-empty quiet">{query || source !== "all" ? "По этим фильтрам игр нет" : "Поддерживаемые установки игр не найдены"}</p>}
        <ul className="game-library" aria-label="Установленные игры">
          {items.map((game) => {
            const bytes = gameBytes(game);
            return <li key={game.id} className="game-row game-card">
              <div className="game-card-meta">
                <span className="game-glyph" aria-hidden="true"><Gamepad2 size={19} /></span>
                <span>{launcherName[game.launcher]} · {driveLabel(game.path)}</span>
              </div>
              <div className="game-card-title"><h2>{game.name}</h2><code title={game.path}>{game.path}</code></div>
              <div className="game-card-footer">
                <span className="tool-field"><strong>{bytes === null ? "—" : size(bytes)}</strong>
                  <small>{game.report ? game.report.estimated ? "Оценка скана" : "По отчёту" : bytes !== null ? "Данные лаунчера" : "Размер неизвестен"}</small></span>
                <div className="game-actions">
                  <button type="button" className="button secondary" disabled={!game.report && scanBusy} onClick={() => onInspect(game)}>
                    {game.report ? "К отчёту" : "Сканировать"}
                  </button>
                  <button type="button" className="icon-button" title="Открыть папку" aria-label={`Открыть папку ${game.name}`} onClick={() => void open(game, false)}><FolderOpen size={16} /></button>
                  {(game.launcher === "steam" || game.launcher === "epic") &&
                    <button type="button" className="icon-button" title={`Открыть ${launcherName[game.launcher]}`} aria-label={`Открыть ${launcherName[game.launcher]} для ${game.name}`}
                      onClick={() => void open(game, true)}><ArrowUpRight size={16} /></button>}
                </div>
              </div>
              {bytes !== null && largest > 0 && <span className="game-capacity" aria-hidden="true"><i style={{ width: `${bytes / largest * 100}%` }} /></span>}
            </li>;
          })}
        </ul>
      </section>
    </main>
  );
}
