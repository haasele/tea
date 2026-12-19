package dev.haasele.tea

import java.io.File

/** A composable function offered for completion. */
data class Composable(val address: String, val short: String?, val signature: String, val file: String)

/** An item for completion: [kind] is struct, value, property or module. */
data class TomlItem(val label: String, val kind: String, val detail: String?, val insert: String)

/** Pure completion data, mirroring `tea lsp` (lsp_complete.rs). */
object TeaCompletionData {
    private val DEF = Regex("""^(?:async def|def) ([A-Za-z0-9_]+)\s*(\(.*)""")

    fun topLevelDefs(text: String): List<Pair<String, String>> =
        text.lines().mapNotNull { line ->
            val m = DEF.find(line) ?: return@mapNotNull null
            val params = m.groupValues[2]
            val close = params.lastIndexOf(')')
            m.groupValues[1] to (if (close >= 0) params.substring(0, close + 1) else params.trimEnd(':'))
        }

    fun scanComposables(root: File): List<Composable> {
        val base = File(root, "composables")
        if (!base.isDirectory) return emptyList()
        val out = ArrayList<Composable>()
        base.walkTopDown()
            .onEnter { !it.name.startsWith(".") && it.name != "__pycache__" }
            .filter { it.isFile && (it.extension == "hy" || it.extension == "py") }
            .sortedBy { it.path }
            .forEach { file ->
                val rel = file.relativeTo(base).path.split(File.separatorChar).toMutableList()
                val stem = rel.removeAt(rel.size - 1).removeSuffix(".hy").removeSuffix(".py")
                if (stem != "__init__") rel.add(stem)
                val namespace = rel.joinToString(".")
                for ((name, signature) in topLevelDefs(file.readText())) {
                    if (name.startsWith("_")) continue
                    out += Composable(
                        address = if (namespace.isEmpty()) name else "$namespace.$name",
                        short = if (rel.lastOrNull() == name) namespace else null,
                        signature = signature,
                        file = "composables/" + file.relativeTo(base).path.replace(File.separatorChar, '/'),
                    )
                }
            }
        return out
    }

    private val SECTIONS = listOf(
        "project" to "Project name and the `semantics = \"hydro\"` switch",
        "types" to "Type mode (strict, implied, none)",
        "app" to "Application entry module",
        "conventions" to "Naming conventions",
        "build" to "Build options such as dead-code pruning",
        "targets.dev" to "Named way to run or build the project",
    )

    private fun keys(section: String): List<Pair<String, String>> = when {
        section == "project" -> listOf("name" to "\"demo\"", "semantics" to "\"hydro\"")
        section == "types" -> listOf("mode" to "\"strict\"")
        section == "app" -> listOf("entry" to "\"executors.main\"")
        section == "build" -> listOf("prune" to "true")
        section.startsWith("targets.") -> listOf("entry" to "\"executors.main\"", "mode" to "\"infuse\"", "output" to "\"dist/app\"", "args" to "[]")
        else -> emptyList()
    }

    private fun values(section: String, key: String): List<String> = when {
        section == "project" && key == "semantics" -> listOf("\"hydro\"")
        section == "types" && key == "mode" -> listOf("\"strict\"", "\"implied\"", "\"none\"")
        section == "build" && key == "prune" -> listOf("true", "false")
        section.startsWith("targets.") && key == "mode" -> listOf("\"infuse\"", "\"brew\"")
        else -> emptyList()
    }

    /** hydro.toml items for the text before the caret on [line] (0-based) of [text]. */
    fun tomlItems(text: String, line: Int, character: Int): List<TomlItem> {
        val lines = text.lines()
        var section = ""
        for (i in 0 until minOf(line, lines.size)) {
            Regex("""^\s*\[\s*([^\]]+?)\s*]\s*$""").find(lines[i])?.let { section = it.groupValues[1] }
        }
        val prefix = (lines.getOrNull(line) ?: "").take(character).trimStart()
        if (prefix.startsWith("[")) return SECTIONS.map { (n, d) -> TomlItem(n, "struct", d, n) }
        val eq = prefix.indexOf('=')
        if (eq >= 0) return values(section, prefix.substring(0, eq).trim()).map { TomlItem(it, "value", null, it) }
        val items = keys(section).map { (k, ex) -> TomlItem(k, "property", "$k = $ex", "$k = $ex") }.toMutableList()
        if (prefix.isEmpty()) SECTIONS.forEach { (n, d) -> items += TomlItem("[$n]", "module", d, "[$n]") }
        return items
    }

    fun afterRun(linePrefix: String): Boolean = Regex("""(^|[^A-Za-z0-9_])run\s+[A-Za-z0-9_.]*$""").containsMatchIn(linePrefix)
}
