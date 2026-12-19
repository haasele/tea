package dev.haasele.tea

import com.google.gson.JsonArray
import com.google.gson.JsonParser

/** One entry of the array `tea check --json` prints on stderr (docs/DIAGNOSTICS.md). */
data class TeaDiagnostic(
    val file: String?,
    val line: Int,
    val col: Int,
    val endCol: Int?,
    val code: String,
    val message: String,
    val help: String?,
) {
    val fullMessage: String get() = if (help.isNullOrBlank()) message else "$message\nhelp: $help"
}

object TeaDiagnostics {
    fun parse(stderr: String): List<TeaDiagnostic> {
        val start = stderr.indexOf('[')
        val end = stderr.lastIndexOf(']')
        if (start < 0 || end < start) return emptyList()
        val array: JsonArray = try {
            JsonParser.parseString(stderr.substring(start, end + 1)).asJsonArray
        } catch (_: Exception) {
            return emptyList()
        }
        return array.mapNotNull { element ->
            val o = element.takeIf { it.isJsonObject }?.asJsonObject ?: return@mapNotNull null
            val line = o.get("line")?.takeIf { it.isJsonPrimitive }?.asInt ?: return@mapNotNull null
            val col = o.get("col")?.takeIf { it.isJsonPrimitive }?.asInt ?: return@mapNotNull null
            TeaDiagnostic(
                file = o.get("file")?.takeIf { it.isJsonPrimitive }?.asString,
                line = line,
                col = col,
                endCol = o.get("end_col")?.takeIf { it.isJsonPrimitive }?.asInt,
                code = o.get("code")?.takeIf { it.isJsonPrimitive }?.asString ?: "",
                message = o.get("message")?.takeIf { it.isJsonPrimitive }?.asString ?: "diagnostic",
                help = o.get("help")?.takeIf { it.isJsonPrimitive }?.asString,
            )
        }
    }

    /** Maps a 1-based byte column to a 0-based UTF-16 index within [line]. */
    fun byteColToIndex(line: String, byteCol: Int): Int {
        val target = maxOf(0, byteCol - 1)
        var bytes = 0
        var index = 0
        while (index < line.length && bytes < target) {
            val cp = line.codePointAt(index)
            bytes += when {
                cp < 0x80 -> 1
                cp < 0x800 -> 2
                cp < 0x10000 -> 3
                else -> 4
            }
            index += Character.charCount(cp)
        }
        return index
    }

    fun docUrl(code: String): String {
        val base = "https://github.com/haasele/hydro/blob/main/docs/"
        return if (Regex("HYD0[45]\\d\\d").matches(code)) base + "HYDRO_SEMANTICS.md#diagnostics-hyd04xx" else base + "DIAGNOSTICS.md"
    }
}
