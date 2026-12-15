/**
 * Entry point for the Studio shell.
 *
 * Four screens, one router: Home, Projects and Settings are pages of
 * `StudioApp`; the editor is `EditorShell`, mounted on demand so its Rust
 * session and WebGL2 context exist only while a project is open. Leaving the
 * editor unmounts the viewport, so a stale context cannot outlive the project.
 */
import { StrictMode, useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { StudioApp } from './ui-kit/studio/StudioApp';
import { EditorShell } from './ui-kit/studio/EditorShell';
import { measureDevice, type DeviceMeasure } from './ui-kit/studio/gpu';
import type { StudioPage } from './ui-kit/studio/model';
import './studio.css';
import './editor.css';

type Screen = StudioPage | 'editor';

function Shell() {
  const [screen, setScreen] = useState<Screen>('home');
  const [projectName, setProjectName] = useState('Untitled');
  const [autoplay, setAutoplay] = useState(false);
  const [device, setDevice] = useState<DeviceMeasure | null>(null);

  // Measured once per page load and cached, so moving between pages does not
  // re-run the GPU benchmark.
  useEffect(() => {
    let alive = true;
    void measureDevice().then((measure) => {
      if (alive) setDevice(measure);
    });
    return () => {
      alive = false;
    };
  }, []);

  const open = (name: string, playing = false) => {
    setProjectName(name.trim() || 'Untitled');
    setAutoplay(playing);
    setScreen('editor');
  };

  // Android hardware back on the menu pages returns to Home instead of leaving
  // the app. The editor installs its own handler, which pops its layers first.
  useEffect(() => {
    if (screen === 'home' || screen === 'editor') return;
    let stop: (() => void) | undefined;
    let disposed = false;
    void (async () => {
      try {
        const { App } = await import('@capacitor/app');
        const handle = await App.addListener('backButton', () => setScreen('home'));
        if (disposed) void handle.remove();
        else stop = () => void handle.remove();
      } catch {
        // The web build has no native back button; the browser owns history.
      }
    })();
    return () => {
      disposed = true;
      stop?.();
    };
  }, [screen]);

  if (screen === 'editor') {
    return (
      <EditorShell
        onBack={() => setScreen('home')}
        onNavigate={(page) => setScreen(page)}
        device={device}
        startName={projectName}
        autoplay={autoplay}
      />
    );
  }

  return (
    <StudioApp
      page={screen}
      onNavigate={(page) => setScreen(page)}
      onOpen={(name) => open(name)}
      onPlay={(name) => open(name, true)}
      projectName={projectName}
      device={device}
    />
  );
}

const container = document.getElementById('studio-root');
if (!container) throw new Error('the studio root element is missing');

createRoot(container).render(
  <StrictMode>
    <Shell />
  </StrictMode>,
);
