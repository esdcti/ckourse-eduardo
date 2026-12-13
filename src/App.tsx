import { useEffect, useState } from "react";
import { Routes, Route, useLocation } from "react-router-dom";
import { AppShell } from "@/components/app-shell/AppShell";
import { Dashboard } from "@/pages/Dashboard";
import { CourseDetail } from "@/pages/CourseDetail";
import { ImportCourse } from "@/pages/ImportCourse";
import { Bookmarks } from "@/pages/Bookmarks";
import { Progress } from "@/pages/Progress";
import { Notes } from "@/pages/Notes";
import { Settings } from "@/pages/Settings";
import { ActivePathContext } from "@/hooks/usePageVisible";
import { sectionMemory } from "@/hooks/useSectionMemory";
import { SettingsContext, useSettingsProvider } from "@/hooks/useSettings";
import {
  UpdaterContext,
  useUpdaterProvider,
  useStartupUpdateCheck,
} from "@/hooks/useUpdater";
import { UpdateBanner } from "@/components/UpdateBanner";
import { YoutubeDownloadBanner } from "@/components/YoutubeDownloadBanner";
import { YoutubeDownloadContext, useYoutubeDownloadProvider } from "@/hooks/useYoutubeDownload";
import { I18nContext, getTranslations, useI18n, type Locale } from "@/lib/i18n";

function routeKey(pathname: string, search: string): string {
  if (pathname.startsWith("/course/")) {
    const section = sectionRoot(pathname, search);
    return `${pathname}::${section}`;
  }
  return pathname;
}

function sectionRoot(pathname: string, search: string): string {
  if (pathname.startsWith("/course/")) {
    const params = new URLSearchParams(search);
    const from = params.get("from");
    return from ? from.split("?")[0] : "/";
  }
  return pathname;
}

const TRANSIENT_ROUTES = new Set(["/import"]);

/**
 * Keep-alive router: caches page instances so they preserve state when
 * navigating away. Course pages are keyed by origin section so the same
 * course opened from Dashboard vs Bookmarks gets separate cached instances.
 * Routes in TRANSIENT_ROUTES always mount fresh.
 */
function KeepAliveRoutes() {
  const location = useLocation();
  const key = routeKey(location.pathname, location.search);
  const isTransient = TRANSIENT_ROUTES.has(location.pathname);

  const [cache, setCache] = useState<Map<string, ReturnType<typeof useLocation>>>(
    () => isTransient ? new Map() : new Map([[key, { ...location }]]),
  );

  useEffect(() => {
    if (isTransient) return;
    const section = sectionRoot(location.pathname, location.search);
    sectionMemory.set(section, location.pathname + location.search);
  }, [location, isTransient]);

  useEffect(() => {
    if (isTransient) return;
    setCache((prev) => {
      const next = new Map(prev);
      next.set(key, { ...location });
      for (const cachedKey of next.keys()) {
        if (cachedKey !== key && cachedKey.startsWith("/course/")) {
          next.delete(cachedKey);
        }
      }
      return next;
    });
  }, [location, key, isTransient]);

  return (
    <ActivePathContext.Provider value={key}>
      {Array.from(cache.entries()).map(([cachedKey, cachedLocation]) => (
        <div
          key={cachedKey}
          style={{ display: cachedKey === key ? undefined : "none" }}
        >
          <Routes location={cachedLocation}>
            <Route path="/" element={<Dashboard />} />
            <Route path="/bookmarks" element={<Bookmarks />} />
            <Route path="/progress" element={<Progress />} />
            <Route path="/notes" element={<Notes />} />
            <Route path="/settings" element={<Settings />} />
            <Route path="/course/:courseId" element={<CourseDetail />} />
          </Routes>
        </div>
      ))}

      {isTransient && (
        <Routes location={location}>
          <Route path="/import" element={<ImportCourse />} />
        </Routes>
      )}
    </ActivePathContext.Provider>
  );
}

import { invoke } from "@tauri-apps/api/core";

import { flushPendingSync, isSyncDirty, onSyncStateChange, syncNow } from "@/lib/store";

/**
 * Sincronismo com a nuvem:
 *  - na inicialização: envia se a nuvem mudou (o backend faz pull+merge antes)
 *    ou se ficaram alterações locais pendentes da sessão anterior;
 *  - ao ir para segundo plano / minimizar / fechar: envia o que estiver pendente
 *    na hora, sem esperar o debounce (no Android o app pode ser morto a qualquer momento).
 */
function StartupSync() {
  const t = useI18n();
  const [syncing, setSyncing] = useState(false);

  useEffect(() => {
    return onSyncStateChange(setSyncing);
  }, []);

  useEffect(() => {
    let cancelled = false;
    async function check() {
      try {
        const status = await invoke<{ needs_sync: boolean; drive_modified_time: string | null }>(
          "check_drive_sync_status",
        );
        if (cancelled) return;
        if (status.needs_sync || isSyncDirty()) {
          await syncNow();
        }
      } catch (e) {
        // Conta do Drive não conectada ou sem internet: nada a fazer.
        console.log("Startup sync skipped or failed:", e);
      }
    }
    check();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const onVisibility = () => {
      if (document.visibilityState === "hidden") void flushPendingSync();
    };
    const onPageHide = () => void flushPendingSync();
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("pagehide", onPageHide);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("pagehide", onPageHide);
    };
  }, []);

  if (!syncing) return null;

  return (
    <div className="fixed top-4 right-4 bg-zinc-800/80 text-white px-3 py-1.5 rounded-full text-xs font-medium z-[9999] flex items-center gap-2 backdrop-blur-md shadow-lg border border-zinc-700/50 pointer-events-none">
      <span className="w-2 h-2 rounded-full bg-blue-500 animate-pulse"></span>
      {t.syncingCloud}
    </div>
  );
}

function App() {
  const settingsCtx = useSettingsProvider();
  const updaterCtx = useUpdaterProvider();
  const ytCtx = useYoutubeDownloadProvider();
  useStartupUpdateCheck(updaterCtx);

  const t = getTranslations(settingsCtx.settings.locale as Locale);

  return (
    <SettingsContext.Provider value={settingsCtx}>
      <I18nContext.Provider value={t}>
        <UpdaterContext.Provider value={updaterCtx}>
          <YoutubeDownloadContext.Provider value={ytCtx}>
            <StartupSync />
            <AppShell>
              <KeepAliveRoutes />
            </AppShell>
            <UpdateBanner />
            <YoutubeDownloadBanner />
          </YoutubeDownloadContext.Provider>
        </UpdaterContext.Provider>
      </I18nContext.Provider>
    </SettingsContext.Provider>
  );
}

export default App;
