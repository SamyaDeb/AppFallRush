/**
 * "Download the app" in the navbar. Only the app.fallrush.fun build has it: vite.config.ts (appDownload) imports this
 * file and turns the `{/* app-download: … *\/}` comments in Home.tsx / TopBar.tsx into JSX when VITE_APP_DOWNLOAD_URL
 * is set. Unset (every live-game build), nothing here is bundled and the dist is byte-for-byte unchanged.
 */
import './app-download.css';

const URL = String(import.meta.env.VITE_APP_DOWNLOAD_URL || '');
/** A direct link to the APK downloads it; a page link (e.g. /download/ while no APK is published) just opens. */
const IS_FILE = /\.apk$/i.test(URL);

export function AppDownload({ variant, tabIndex }: { variant: 'top' | 'bar'; tabIndex?: number }) {
  if (!URL) return null;
  return (
    <a className={variant === 'top' ? 'navlink btn navdl' : 'tb-play tb-dl'} href={URL} download={IS_FILE ? 'fall-rush-arena.apk' : undefined} tabIndex={tabIndex}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M12 4v11M7 10l5 5 5-5M5 20h14" />
      </svg>
      Download the app
    </a>
  );
}
