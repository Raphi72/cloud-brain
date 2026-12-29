package com.cloudbrain.app

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.WebViewAssetLoader
import org.json.JSONObject

/** L'app du téléphone : envoyer des liens au PC et voir où en est chacun. Tout le reste vit sur le PC. */
class MainActivity : Activity() {
    lateinit var web: WebView

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val loader = WebViewAssetLoader.Builder()
            .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(this))
            .build()
        web = WebView(this).apply {
            setBackgroundColor(0xFF0F1012.toInt())
            settings.javaScriptEnabled = true
            // « Tester » parle au PC en http (Tailscale ou Wi-Fi) depuis la page locale en https
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
            addJavascriptInterface(Bridge(this@MainActivity), "BrainNative")
            webViewClient = object : WebViewClient() {
                override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
                    loader.shouldInterceptRequest(request.url)

                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                    if (request.url.host == "appassets.androidplatform.net") return false
                    startActivity(Intent(Intent.ACTION_VIEW, request.url))
                    return true
                }
            }
        }
        setContentView(web)
        web.loadUrl("https://appassets.androidplatform.net/assets/phone/index.html")
        Brain.scheduleFlush(this)
    }

    override fun onResume() {
        super.onResume()
        if (::web.isInitialized) web.evaluateJavascript("window.refresh && window.refresh()", null)
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        // replie d'abord les réglages s'ils sont ouverts, sinon quitte
        web.evaluateJavascript("(function(){var d=document.querySelector('details[open]');if(d){d.open=false;return 1}return 0})()") { r ->
            if (r != "1") finish()
        }
    }

    class Bridge(private val act: MainActivity) {
        @JavascriptInterface
        fun getConfig(): String = JSONObject().put("url", Brain.url(act)).put("token", Brain.token(act)).toString()

        @JavascriptInterface
        fun saveConfig(url: String, token: String) {
            Brain.saveConfig(act, url, token)
            Brain.scheduleFlush(act)
        }

        @JavascriptInterface
        fun getHistory(): String = Brain.history(act).toString()

        /** Lien collé dans l'app : envoyé comme un partage, la réponse revient à la page. */
        @JavascriptInterface
        fun submitAsync(text: String) {
            Thread {
                val m = Brain.submit(act.applicationContext, text)
                act.runOnUiThread { act.web.evaluateJavascript("window.submitted(${JSONObject.quote(m)})", null) }
            }.start()
        }

        @JavascriptInterface
        fun flushQueue() = Brain.scheduleFlush(act)

        @JavascriptInterface
        fun openExternal(url: String) {
            act.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }
}
