package dev.haasele.tea

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class PureLogicTest {
    private val toml = """
        [project]
        name = "demo"
        semantics = "hydro"   # activates the mode

        [types]
        mode = "implied"

        [app]
        entry = "executors.main"

        [targets.dev]
        mode = "infuse"
        args = ["--verbose", "a b"]

        [targets.release]
        entry = "executors.cli"
        mode = "brew"
        output = "dist/app"
    """.trimIndent()

    @Test
    fun hydroTomlSemanticsTypesEntryAndTargets() {
        val config = HydroToml.parseConfig(toml)
        assertTrue(config.hydroSemantics)
        assertEquals("implied", config.typesMode)
        assertEquals(listOf("dev", "release"), config.targets.map { it.name })
        assertEquals(listOf("--verbose", "a b"), config.targets[0].args)
        assertEquals("executors.cli", config.targets[1].entry)
        assertEquals("dist/app", config.targets[1].output)
    }

    @Test
    fun withoutTheKeyNothingIsActivated() {
        assertFalse(HydroToml.parseConfig("[project]\nname = \"x\"\n").hydroSemantics)
        assertTrue(HydroToml.parseConfig("semantics = \"hydro\"\n").hydroSemantics)
    }

    @Test
    fun malformedLinesAreReported() {
        val (_, errors) = HydroToml.parse("[project]\nnot toml\n")
        assertEquals(1, errors.size)
        assertEquals(1, errors[0].line)
    }

    @Test
    fun diagnosticsJsonOnStderr() {
        val list = TeaDiagnostics.parse("""noise [{"file":"a.hy","line":2,"col":7,"end_col":12,"code":"HYD0403","message":"m","help":null}]""")
        assertEquals(1, list.size)
        assertEquals("HYD0403", list[0].code)
        assertEquals(12, list[0].endCol)
        assertTrue(TeaDiagnostics.parse("nothing").isEmpty())
        assertTrue(TeaDiagnostics.parse("[broken").isEmpty())
    }

    @Test
    fun byteColumnsBecomeUtf16Indices() {
        assertEquals(2, TeaDiagnostics.byteColToIndex("abc", 3))
        assertEquals(2, TeaDiagnostics.byteColToIndex("é=1", 4))
        assertEquals(2, TeaDiagnostics.byteColToIndex("😀x", 5))
    }

    @Test
    fun codeLinksPickTheRightDocument() {
        assertTrue(TeaDiagnostics.docUrl("HYD0403").contains("HYDRO_SEMANTICS.md"))
        assertTrue(TeaDiagnostics.docUrl("HYD0202").contains("DIAGNOSTICS.md"))
    }
}
