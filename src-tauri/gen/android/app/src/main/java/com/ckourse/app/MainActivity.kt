package com.ckourse.app

import android.content.pm.ActivityInfo
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

/**
 * Activity principal do Ckourse no Android.
 *
 * Tela cheia do player de vídeo:
 * o WebChromeClient do wry (RustWebChromeClient) encerra imediatamente qualquer
 * `requestFullscreen()` (chama `onCustomViewHidden()` dentro de `onShowCustomView`),
 * e `screen.orientation.lock()` não funciona dentro do WebView. Por isso a tela
 * cheia no Android é feita aqui, nativamente, por meio de uma ponte JavaScript
 * (`window.CkourseNative`) chamada pelo VideoPlayer:
 *  - força orientação paisagem (sensor, gira para os dois lados);
 *  - esconde barra de status e barra de navegação (modo imersivo);
 *  - ocupa a área do recorte da câmera (notch);
 *  - mantém a tela ligada enquanto o vídeo está em tela cheia;
 *  - o botão/gesto "voltar" sai da tela cheia em vez de sair da página.
 */
class MainActivity : TauriActivity() {
  private var webViewRef: WebView? = null

  @Volatile
  private var videoFullscreen = false

  private val fullscreenBackCallback = object : OnBackPressedCallback(false) {
    override fun handleOnBackPressed() {
      applyVideoFullscreen(false)
      notifyWebFullscreenExited()
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    webViewRef = webView
    // Chamado antes da primeira navegação ser efetivada, então a interface já
    // está disponível no carregamento inicial da página.
    webView.addJavascriptInterface(NativeBridge(), "CkourseNative")
  }

  /** Ponte exposta ao JavaScript como `window.CkourseNative`. */
  inner class NativeBridge {
    @JavascriptInterface
    fun setVideoFullscreen(enabled: Boolean) {
      runOnUiThread { applyVideoFullscreen(enabled) }
    }

    @JavascriptInterface
    fun isVideoFullscreen(): Boolean = videoFullscreen
  }

  private fun applyVideoFullscreen(enabled: Boolean) {
    videoFullscreen = enabled
    val controller = WindowCompat.getInsetsController(window, window.decorView)

    if (enabled) {
      requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
      controller.systemBarsBehavior =
        WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
      controller.hide(WindowInsetsCompat.Type.systemBars())
      window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      setCutoutMode(true)

      // Re-registra para ficar no topo da pilha de callbacks de "voltar"
      // (acima do tratamento padrão do Tauri).
      fullscreenBackCallback.remove()
      fullscreenBackCallback.isEnabled = true
      onBackPressedDispatcher.addCallback(this, fullscreenBackCallback)
    } else {
      requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
      controller.show(WindowInsetsCompat.Type.systemBars())
      window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      setCutoutMode(false)
      fullscreenBackCallback.isEnabled = false
      fullscreenBackCallback.remove()
    }
  }

  private fun setCutoutMode(fullscreen: Boolean) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
      val attrs = window.attributes
      attrs.layoutInDisplayCutoutMode = if (fullscreen) {
        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
      } else {
        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_DEFAULT
      }
      window.attributes = attrs
    }
  }

  /** Avisa o frontend que a tela cheia foi encerrada pelo lado nativo (botão voltar). */
  private fun notifyWebFullscreenExited() {
    val webView = webViewRef ?: return
    webView.post {
      webView.evaluateJavascript(
        "window.dispatchEvent(new CustomEvent('ckourse:native-fullscreen-exit'));",
        null
      )
    }
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    // Diálogos, notificações e a troca de apps fazem as barras reaparecerem:
    // reaplica o modo imersivo ao recuperar o foco.
    if (hasFocus && videoFullscreen) {
      applyVideoFullscreen(true)
    }
  }

  override fun onResume() {
    super.onResume()
    if (videoFullscreen) {
      applyVideoFullscreen(true)
    }
  }
}
