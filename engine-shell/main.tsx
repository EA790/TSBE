/**
 * Engine shell entry point.
 *
 * This route is the engine's own interface — menus, panels and tooling for the
 * Rust core. It is deliberately separate from the game in `src/`: the game is
 * canvas-rendered and untouched, and nothing here imports it.
 */
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import './styles.css';

const container = document.getElementById('engine-root');
if (!container) throw new Error('the engine root element is missing');

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
