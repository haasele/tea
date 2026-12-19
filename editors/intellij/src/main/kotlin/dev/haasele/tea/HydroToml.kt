package dev.haasele.tea

/** One `[targets.NAME]` entry of `hydro.toml`. */
data class HydroTarget(
    val name: String,
    val entry: String,
    val mode: String,
    val output: String?,
    val args: List<String>,
)

/** The parts of `hydro.toml` the plugin needs (docs/HYDRO_SEMANTICS.md). */
data class HydroConfig(
    val name: String,
    val hydroSemantics: Boolean,
    val typesMode: String,
    val entry: String,
    val targets: List<HydroTarget>,
)

class TomlError(val line: Int, val message: String)

/** Minimal reader for the `hydro.toml` subset: sections, strings, booleans, integers, string arrays. */
object HydroToml {
    @Suppress("UNCHECKED_CAST")
    fun parse(text: String): Pair<Map<String, Any>, List<TomlError>> {
        val root = LinkedHashMap<String, Any>()
        var table: MutableMap<String, Any> = root
        val errors = ArrayList<TomlError>()
        text.lines().forEachIndexed { index, rawLine ->
            val line = stripComment(rawLine).trim()
            if (line.isEmpty()) return@forEachIndexed
            val header = HEADER.matchEntire(line)
            if (header != null) {
                table = root
                for (part in header.groupValues[1].split('.').map { it.trim() }) {
                    val next = table.getOrPut(part) { LinkedHashMap<String, Any>() }
                    table = next as? MutableMap<String, Any> ?: LinkedHashMap<String, Any>().also { table[part] = it }
                }
                return@forEachIndexed
            }
            val pair = PAIR.matchEntire(line)
            if (pair == null) {
                errors += TomlError(index, "unrecognised line: $line")
                return@forEachIndexed
            }
            val value = parseValue(pair.groupValues[2].trim())
            if (value == null) {
                errors += TomlError(index, "unsupported value: ${pair.groupValues[2].trim()}")
                return@forEachIndexed
            }
            table[pair.groupValues[1]] = value
        }
        return root to errors
    }

    private val HEADER = Regex("""\[\s*([A-Za-z0-9_-]+(?:\s*\.\s*[A-Za-z0-9_-]+)*)\s*]""")
    private val PAIR = Regex("""([A-Za-z0-9_-]+)\s*=\s*(.+)""")

    private fun stripComment(line: String): String {
        var quote: Char? = null
        var i = 0
        while (i < line.length) {
            val ch = line[i]
            if (quote != null) {
                if (ch == '\\' && quote == '"') i++ else if (ch == quote) quote = null
            } else if (ch == '"' || ch == '\'') {
                quote = ch
            } else if (ch == '#') {
                return line.substring(0, i)
            }
            i++
        }
        return line
    }

    private fun parseValue(text: String): Any? {
        if (text == "true") return true
        if (text == "false") return false
        text.toLongOrNull()?.let { return it }
        if (text.length >= 2 && text.startsWith('"') && text.endsWith('"')) {
            return text.substring(1, text.length - 1).replace(Regex("""\\(["\\])"""), "$1")
        }
        if (text.length >= 2 && text.startsWith('\'') && text.endsWith('\'')) return text.substring(1, text.length - 1)
        if (text.startsWith('[') && text.endsWith(']')) {
            val inner = text.substring(1, text.length - 1).trim()
            if (inner.isEmpty()) return emptyList<String>()
            val items = ArrayList<String>()
            val re = Regex("""\s*("(?:[^"\\]|\\.)*"|'[^']*')\s*(?:,|$)""")
            var pos = 0
            while (pos < inner.length) {
                val m = re.matchAt(inner, pos) ?: return null
                items += parseValue(m.groupValues[1]) as? String ?: return null
                pos = m.range.last + 1
            }
            return items
        }
        return null
    }

    @Suppress("UNCHECKED_CAST")
    fun summarize(doc: Map<String, Any>): HydroConfig {
        val project = doc["project"] as? Map<String, Any> ?: emptyMap()
        val app = doc["app"] as? Map<String, Any> ?: emptyMap()
        val types = doc["types"] as? Map<String, Any> ?: emptyMap()
        val semantics = project["semantics"] ?: doc["semantics"]
        val targets = (doc["targets"] as? Map<String, Any> ?: emptyMap()).mapNotNull { (name, value) ->
            val table = value as? Map<String, Any> ?: return@mapNotNull null
            HydroTarget(
                name = name,
                entry = table["entry"] as? String ?: app["entry"] as? String ?: "executors.main",
                mode = table["mode"] as? String ?: "infuse",
                output = table["output"] as? String,
                args = (table["args"] as? List<*>)?.filterIsInstance<String>() ?: emptyList(),
            )
        }
        return HydroConfig(
            name = project["name"] as? String ?: "",
            hydroSemantics = semantics == "hydro",
            typesMode = types["mode"] as? String ?: "strict",
            entry = app["entry"] as? String ?: "executors.main",
            targets = targets,
        )
    }

    fun parseConfig(text: String): HydroConfig = summarize(parse(text).first)
}
