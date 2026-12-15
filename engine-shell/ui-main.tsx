/** Entry point for the React interface bench. */
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { UiApp } from './ui-kit/UiApp';
import './styles.css';
import './ui.css';

const container = document.getElementById('ui-root');
if (!container) throw new Error('the ui root element is missing');

createRoot(container).render(
  <StrictMode>
    <UiApp />
  </StrictMode>,
);
