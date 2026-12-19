package dev.haasele.tea

import java.io.File
import java.util.concurrent.ConcurrentHashMap

/** A Hydro project: the directory holding `hydro.toml` plus its parsed configuration. */
data class TeaProject(val root: File, val config: HydroConfig) {
    val hydroSemantics: Boolean get() = effectiveSemantics(config.hydroSemantics)
}

fun effectiveSemantics(detected: Boolean): Boolean = when (TeaSettings.get().hydroSemantics) {
    "on" -> true
    "off" -> false
    else -> detected
}

val LAYERS = listOf("composables", "models", "executors", "connectors", "api")

object TeaProjects {
    private val cache = ConcurrentHashMap<File, Pair<Long, HydroConfig>>()

    /** Nearest directory at or above [start] that contains `hydro.toml`. */
    fun findRoot(start: File): File? {
        var dir: File? = if (start.isFile) start.parentFile else start
        while (dir != null) {
            if (File(dir, "hydro.toml").isFile) return dir
            dir = dir.parentFile
        }
        return null
    }

    fun forFile(file: File): TeaProject? {
        val root = findRoot(file) ?: return null
        val toml = File(root, "hydro.toml")
        val stamp = toml.lastModified()
        val cached = cache[root]
        if (cached != null && cached.first == stamp) return TeaProject(root, cached.second)
        val config = try {
            HydroToml.parseConfig(toml.readText())
        } catch (_: Exception) {
            return null
        }
        cache[root] = stamp to config
        return TeaProject(root, config)
    }

    /** Layer directory name of [file] within [root], or null. */
    fun layerOf(root: File, file: File): String? {
        val relative = try {
            file.relativeTo(root).path.split(File.separatorChar)
        } catch (_: Exception) {
            return null
        }
        return relative.firstOrNull()?.takeIf { it in LAYERS }
    }
}
