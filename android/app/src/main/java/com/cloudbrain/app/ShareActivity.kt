package com.cloudbrain.app

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.widget.Toast

/**
 * Reçoit le lien depuis le bouton « Partager » d'une app, l'enregistre et se ferme aussitôt.
 * L'enregistrement se fait ici, avant finish() : dès que l'écran se ferme, Android peut tuer l'app.
 */
class ShareActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val text = listOfNotNull(
            intent?.getStringExtra(Intent.EXTRA_TEXT),
            intent?.getStringExtra(Intent.EXTRA_SUBJECT),
        ).firstOrNull { it.contains("http") }
        val msg = if (text == null) "Cloud Brain : aucun lien dans ce partage" else Brain.keep(applicationContext, text)
        Toast.makeText(applicationContext, msg, Toast.LENGTH_LONG).show()
        finish()
    }
}
