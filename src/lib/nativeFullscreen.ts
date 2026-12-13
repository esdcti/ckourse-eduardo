/**
 * Ponte para a tela cheia nativa do Android.
 *
 * No Android o WebView do Tauri/wry encerra imediatamente qualquer
 * `element.requestFullscreen()` e não suporta `screen.orientation.lock()`.
 * A `MainActivity.kt` expõe `window.CkourseNative`, que gira a tela para
 * paisagem, esconde as barras do sistema (modo imersivo) e mantém a tela ligada.
 *
 * No desktop (e no navegador) a interface não existe e o player usa a
 * Fullscreen API padrão do DOM.
 */

interface CkourseNativeBridge {
  setVideoFullscreen(enabled: boolean): void;
  isVideoFullscreen?(): boolean;
}

declare global {
  interface Window {
    CkourseNative?: CkourseNativeBridge;
  }
}

/** Evento disparado pelo lado nativo quando a tela cheia é encerrada (ex.: botão voltar). */
export const NATIVE_FULLSCREEN_EXIT_EVENT = "ckourse:native-fullscreen-exit";

/** Atributo colocado no <html> enquanto o vídeo está em tela cheia (esconde a UI do app). */
export const VIDEO_FULLSCREEN_ATTR = "data-video-fullscreen";

export function hasNativeFullscreen(): boolean {
  return typeof window !== "undefined" && typeof window.CkourseNative?.setVideoFullscreen === "function";
}

export function setNativeFullscreen(enabled: boolean): void {
  try {
    window.CkourseNative?.setVideoFullscreen(enabled);
  } catch (e) {
    console.warn("[fullscreen] native bridge failed", e);
  }
}

/** Marca o documento para que o CSS esconda cabeçalho/barra de navegação do app. */
export function markDocumentVideoFullscreen(enabled: boolean): void {
  const root = document.documentElement;
  if (enabled) root.setAttribute(VIDEO_FULLSCREEN_ATTR, "");
  else root.removeAttribute(VIDEO_FULLSCREEN_ATTR);
}
