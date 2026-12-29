package com.cloudbrain.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/**
 * La passerelle vers le PC : réglages, file d'attente et historique des liens partagés.
 *
 * Envoi direct au PC si possible ; sinon dépôt dans un canal privé ntfy.sh (le « relais »)
 * que le PC relève. Un lien reste dans la file jusqu'à ce que le PC accuse réception.
 *
 * Règle d'or : un lien est écrit sur le téléphone AVANT toute tentative d'envoi. Android peut tuer
 * l'app une seconde après un partage ; un lien seulement « en cours d'envoi » serait perdu.
 */
object Brain {
    private const val PREFS = "brain"
    private const val RELAY = "https://ntfy.sh"
    private const val RESEND_AFTER_MS = 10 * 3600 * 1000L // ntfy garde les messages 12 h
    private const val HISTORY_MAX = 300
    private const val FLUSH_JOB = 1

    /** Un seul envoi à la fois (le partage, l'app ouverte et la tâche de fond peuvent se croiser). */
    private val network = Any()

    private fun prefs(ctx: Context) = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun url(ctx: Context) = prefs(ctx).getString("url", "") ?: ""
    fun token(ctx: Context) = prefs(ctx).getString("token", "") ?: ""

    fun saveConfig(ctx: Context, url: String, token: String) {
        prefs(ctx).edit().putString("url", url.trim().trimEnd('/')).putString("token", token.trim()).apply()
    }

    /** Canal du relais, dérivé du jeton (même calcul que sur le PC). */
    private fun topic(ctx: Context): String {
        val digest = MessageDigest.getInstance("SHA-256").digest("cloudbrain:${token(ctx)}".toByteArray())
        return "cb-" + digest.joinToString("") { "%02x".format(it) }.take(32)
    }

    // ------------------------------------------------------------ file d'attente
    @Synchronized
    fun queue(ctx: Context): MutableList<String> {
        val arr = JSONArray(prefs(ctx).getString("queue", "[]") ?: "[]")
        return MutableList(arr.length()) { arr.getString(it) }
    }

    @Synchronized
    private fun saveQueue(ctx: Context, q: List<String>) {
        prefs(ctx).edit().putString("queue", JSONArray(q).toString()).commit()
    }

    @Synchronized
    fun enqueue(ctx: Context, text: String) {
        val q = queue(ctx)
        if (text !in q) q.add(text)
        saveQueue(ctx, q)
    }

    @Synchronized
    fun remove(ctx: Context, text: String) {
        val q = queue(ctx)
        q.remove(text)
        saveQueue(ctx, q)
        val r = relayed(ctx)
        r.remove(text)
        prefs(ctx).edit().putString("relayed", r.toString()).apply()
    }

    @Synchronized
    private fun relayed(ctx: Context) = JSONObject(prefs(ctx).getString("relayed", "{}") ?: "{}")

    @Synchronized
    private fun markRelayed(ctx: Context, text: String) {
        val r = relayed(ctx).put(text, System.currentTimeMillis())
        prefs(ctx).edit().putString("relayed", r.toString()).apply()
    }

    fun isRelayed(ctx: Context, text: String) = relayed(ctx).has(text)

    // ------------------------------------------------------------ envoi direct
    /** Envoie un lien au PC. Renvoie (code HTTP, erreur ou null). Code -1 = PC injoignable. */
    private fun send(ctx: Context, text: String): Pair<Int, String?> {
        val base = url(ctx)
        if (base.isEmpty()) return -1 to "Adresse du PC non configurée"
        return try {
            val c = URL("$base/api/items").openConnection() as HttpURLConnection
            c.connectTimeout = 2500 // PC injoignable (Tailscale coupé) : on passe vite au relais
            c.readTimeout = 8000
            c.requestMethod = "POST"
            c.doOutput = true
            c.setRequestProperty("Content-Type", "application/json")
            c.setRequestProperty("X-Brain-Token", token(ctx))
            c.outputStream.use { it.write(JSONObject().put("url", text).toString().toByteArray()) }
            val code = c.responseCode
            val body = (if (code < 400) c.inputStream else c.errorStream)?.bufferedReader()?.readText() ?: ""
            if (code in 200..299) {
                val created = runCatching { JSONObject(body).getBoolean("created") }.getOrDefault(true)
                code to (if (created) null else "déjà là")
            } else {
                code to runCatching { JSONObject(body).getString("detail") }.getOrDefault("Erreur $code")
            }
        } catch (e: Exception) {
            -1 to "PC injoignable"
        }
    }

    // ------------------------------------------------------------ historique
    /** Les liens partagés, du plus récent au plus ancien : {text, at, state, msg}. */
    @Synchronized
    fun history(ctx: Context): JSONArray =
        runCatching { JSONArray(prefs(ctx).getString("history", "[]") ?: "[]") }.getOrDefault(JSONArray())

    /** Nouveau partage : en tête de liste (un lien partagé à nouveau remonte). */
    @Synchronized
    fun record(ctx: Context, text: String, state: String, msg: String = "") {
        val old = history(ctx)
        val out = JSONArray().put(JSONObject().put("text", text).put("at", System.currentTimeMillis()).put("state", state).put("msg", msg))
        for (i in 0 until old.length()) {
            val e = old.optJSONObject(i) ?: continue
            if (e.optString("text") != text && out.length() < HISTORY_MAX) out.put(e)
        }
        prefs(ctx).edit().putString("history", out.toString()).commit()
    }

    /** Le lien a changé d'état (parti de la file, reçu via le relais…) : mis à jour sur place. */
    @Synchronized
    fun mark(ctx: Context, text: String, state: String, msg: String = "") {
        val h = history(ctx)
        for (i in 0 until h.length()) {
            val e = h.optJSONObject(i) ?: continue
            if (e.optString("text") == text) {
                e.put("state", state).put("msg", msg)
                prefs(ctx).edit().putString("history", h.toString()).apply()
                return
            }
        }
        record(ctx, text, state, msg)
    }

    // ------------------------------------------------------------ partage
    /** Garde le lien sur le téléphone, puis confie l'envoi à Android. Rapide : aucun accès au réseau ici. */
    fun keep(ctx: Context, text: String): String {
        val link = text.trim()
        enqueue(ctx, link)
        if (token(ctx).isEmpty()) {
            record(ctx, link, "queued", "Relie l'app à ton PC")
            return "Cloud Brain : lien gardé. Relie l'app à ton PC pour l'envoyer."
        }
        record(ctx, link, "queued")
        scheduleFlush(ctx)
        return "🧠 Lien enregistré, il part vers ton PC"
    }

    /** Un lien collé dans l'app : gardé d'abord, puis envoyé tout de suite. Renvoie le message à afficher. */
    fun submit(ctx: Context, text: String): String {
        val link = text.trim()
        val kept = keep(ctx, link)
        if (token(ctx).isEmpty()) return kept
        flush(ctx)
        val h = history(ctx)
        val e = (0 until h.length()).mapNotNull { h.optJSONObject(it) }.firstOrNull { it.optString("text") == link }
        return when (e?.optString("state")) {
            "sent" -> "🧠 Envoyé au cerveau, analyse en cours"
            "received", "dup" -> "🧠 Déjà dans ton cerveau"
            "relayed" -> "🧠 Envoyé via le relais : ton PC l'analysera dès qu'il est allumé"
            "error" -> "Cloud Brain : ${e.optString("msg")}"
            else -> "Pas de réseau : lien gardé, envoi automatique plus tard"
        }
    }

    // ------------------------------------------------------------ relais ntfy
    /** Dépose le lien dans le relais. true si ntfy l'a bien reçu. */
    fun relay(ctx: Context, text: String): Boolean {
        if (token(ctx).isEmpty()) return false
        return try {
            val c = URL("$RELAY/${topic(ctx)}").openConnection() as HttpURLConnection
            c.connectTimeout = 10000
            c.readTimeout = 10000
            c.requestMethod = "POST"
            c.doOutput = true
            c.setRequestProperty("Title", "Cloud Brain")
            c.outputStream.use { it.write(text.toByteArray()) }
            val ok = c.responseCode in 200..299
            if (ok) markRelayed(ctx, text)
            ok
        } catch (e: Exception) {
            false
        }
    }

    /** Liens dont le PC a accusé réception via le relais. */
    private fun acks(ctx: Context): Set<String> = try {
        val c = URL("$RELAY/${topic(ctx)}-ack/json?poll=1&since=24h").openConnection() as HttpURLConnection
        c.connectTimeout = 10000
        c.readTimeout = 15000
        c.inputStream.bufferedReader().readLines()
            .mapNotNull { runCatching { JSONObject(it) }.getOrNull() }
            .filter { it.optString("event") == "message" }
            .map { it.optString("message") }
            .toSet()
    } catch (e: Exception) {
        emptySet()
    }

    /** Envoie toute la file : direct, sinon relais. Renvoie true s'il reste des liens en attente. */
    fun flush(ctx: Context): Boolean = synchronized(network) {
        if (token(ctx).isEmpty() || queue(ctx).isEmpty()) return@synchronized false
        val acked = if (queue(ctx).any { isRelayed(ctx, it) }) acks(ctx) else emptySet()
        var pcDown = false // inutile d'attendre le PC à chaque lien s'il n'a pas répondu au premier
        for (text in queue(ctx)) {
            if (text.trim() in acked) { mark(ctx, text, "received"); remove(ctx, text); continue }
            val viaRelay = isRelayed(ctx, text)
            val (code, err) = if (pcDown) -1 to "PC injoignable" else send(ctx, text)
            // L'historique est mis à jour avant de sortir le lien de la file : jamais l'inverse.
            when {
                err == null -> { mark(ctx, text, "sent"); remove(ctx, text) }
                // déjà sur le PC : soit arrivé par le relais entre-temps, soit partagé avant
                err == "déjà là" -> { mark(ctx, text, if (viaRelay) "received" else "dup"); remove(ctx, text) }
                code == 400 -> { mark(ctx, text, "error", err); remove(ctx, text) } // pas de lien dedans : inutile de réessayer
                code == -1 -> {
                    pcDown = true
                    val at = relayed(ctx).optLong(text, 0L)
                    if ((at == 0L || System.currentTimeMillis() - at > RESEND_AFTER_MS) && relay(ctx, text)) mark(ctx, text, "relayed")
                }
                else -> mark(ctx, text, "queued", err) // jeton refusé, erreur du PC… : on garde et on réessaiera
            }
        }
        queue(ctx).isNotEmpty()
    }

    /**
     * Confie l'envoi de la file à Android : tout de suite s'il y a du réseau, même app fermée, puis à nouveau
     * jusqu'à l'accusé du PC. La tâche survit si l'app est tuée ou si le téléphone redémarre.
     *
     * JobScheduler directement, et pas WorkManager : quand Samsung tuait l'app en plein envoi, WorkManager
     * reprenait le travail hors du planificateur ; coupé une seconde fois, plus rien ne le relançait.
     */
    fun scheduleFlush(ctx: Context) {
        val js = ctx.getSystemService(JobScheduler::class.java)
        val service = ComponentName(ctx, FlushJob::class.java)
        js.allPendingJobs.filter { it.service != service }.forEach { js.cancel(it.id) } // tâches des versions précédentes
        if (queue(ctx).isEmpty()) return
        val job = JobInfo.Builder(FLUSH_JOB, service)
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            .setBackoffCriteria(30_000, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
            .setPersisted(true)
        if (Build.VERSION.SDK_INT >= 31) {
            job.setExpedited(true)
            if (js.schedule(job.build()) == JobScheduler.RESULT_SUCCESS) return
            job.setExpedited(false) // quota de tâches urgentes épuisé
        }
        js.schedule(job.build())
    }
}

/** L'envoi en arrière-plan : tant qu'il n'est pas terminé, Android ne gèle pas l'app et le relance s'il la tue. */
class FlushJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        Thread {
            val left = runCatching { Brain.flush(applicationContext) }.getOrDefault(true)
            jobFinished(params, left) // reste des liens sans accusé : Android réessaiera
        }.start()
        return true
    }

    override fun onStopJob(params: JobParameters) = true
}
