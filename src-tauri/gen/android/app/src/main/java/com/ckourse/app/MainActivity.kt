package com.ckourse.app

import android.content.pm.ActivityInfo
import android.os.Bundle
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : TauriActivity() {
  private var webViewRef: WebView? = null
  private var isVideoFullscreen = false

  // Enquanto o player está em tela cheia, o botão "voltar" sai da tela cheia
  // em vez de navegar para a página anterior.
  private val fullscreenBackCallback = object : OnBackPressedCallback(false) {
    override fun handleOnBackPressed() {
      webViewRef?.evaluateJavascript(
        "window.__ckourseExitFullscreen && window.__ckourseExitFullscreen()",
        null
      )
      setVideoFullscreen(false)
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onWebViewCreate(webView: WebView) {
    webViewRef = webView
    webView.addJavascriptInterface(FullscreenBridge(), "CkourseAndroid")
    // Registrado depois do callback do Wry, portanto tem prioridade quando habilitado.
    onBackPressedDispatcher.addCallback(this, fullscreenBackCallback)
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    // O Android pode reexibir as barras ao voltar de outra janela (notificações, etc.)
    if (hasFocus && isVideoFullscreen) applySystemBars(true)
  }

  private fun applySystemBars(fullscreen: Boolean) {
    val controller = WindowCompat.getInsetsController(window, window.decorView)
    if (fullscreen) {
      controller.systemBarsBehavior =
        WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
      controller.hide(WindowInsetsCompat.Type.systemBars())
    } else {
      controller.show(WindowInsetsCompat.Type.systemBars())
    }
  }

  private fun setVideoFullscreen(fullscreen: Boolean) {
    isVideoFullscreen = fullscreen
    fullscreenBackCallback.isEnabled = fullscreen
    applySystemBars(fullscreen)
    requestedOrientation = if (fullscreen) {
      ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
    } else {
      ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
    }
  }

  inner class FullscreenBridge {
    @JavascriptInterface
    fun setFullscreen(fullscreen: Boolean) {
      runOnUiThread { setVideoFullscreen(fullscreen) }
    }
  }
}
