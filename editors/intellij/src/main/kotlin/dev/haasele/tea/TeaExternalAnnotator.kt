package dev.haasele.tea

import com.intellij.lang.annotation.AnnotationHolder
import com.intellij.lang.annotation.ExternalAnnotator
import com.intellij.lang.annotation.HighlightSeverity
import com.intellij.openapi.editor.Editor
import com.intellij.openapi.util.TextRange
import com.intellij.psi.PsiFile
import java.io.File

/** Shows `tea check --json` diagnostics for `.hy` and Python files (checks the saved file). */
class TeaExternalAnnotator : ExternalAnnotator<TeaExternalAnnotator.Info, List<TeaDiagnostic>>() {
    data class Info(val file: File, val project: TeaProject?)

    override fun collectInformation(file: PsiFile, editor: Editor, hasErrors: Boolean): Info? {
        if (!TeaSettings.get().checkEnabled) return null
        val path = file.virtualFile?.takeIf { it.isInLocalFileSystem }?.path ?: return null
        val extension = path.substringAfterLast('.', "")
        if (extension != "hy" && extension != "py") return null
        val ioFile = File(path)
        return Info(ioFile, TeaProjects.forFile(ioFile))
    }

    override fun doAnnotate(info: Info?): List<TeaDiagnostic> {
        info ?: return emptyList()
        val workDir = info.project?.root ?: info.file.parentFile
        val args = TeaRunner.args("check", info.project, "--json", "--no-color", info.file.path)
        val (_, stderr) = TeaRunner.capture(args, workDir) ?: return emptyList()
        return TeaDiagnostics.parse(stderr).filter { d ->
            d.file == null || File(workDir, d.file).canonicalFile == info.file.canonicalFile
        }
    }

    override fun apply(file: PsiFile, result: List<TeaDiagnostic>?, holder: AnnotationHolder) {
        val document = file.viewProvider.document ?: return
        for (d in result ?: return) {
            val row = (d.line - 1).coerceIn(0, maxOf(0, document.lineCount - 1))
            val lineStart = document.getLineStartOffset(row)
            val lineEnd = document.getLineEndOffset(row)
            val text = document.getText(TextRange(lineStart, lineEnd))
            val start = lineStart + TeaDiagnostics.byteColToIndex(text, d.col)
            var end = if (d.endCol != null && d.endCol > d.col) lineStart + TeaDiagnostics.byteColToIndex(text, d.endCol) else start
            if (end <= start) end = minOf(lineEnd, start + 1)
            if (end <= start) continue
            val prefix = if (d.code.isNotEmpty()) "${d.code}: " else ""
            holder.newAnnotation(HighlightSeverity.ERROR, prefix + d.fullMessage)
                .range(TextRange(start, end))
                .tooltip("<html>${d.fullMessage.replace("&", "&amp;").replace("<", "&lt;").replace("\n", "<br>")}" +
                    "<br><a href=\"${TeaDiagnostics.docUrl(d.code)}\">${d.code}</a></html>")
                .create()
        }
    }
}
