package dev.haasele.tea

import com.intellij.codeInsight.completion.CompletionContributor
import com.intellij.codeInsight.completion.CompletionParameters
import com.intellij.codeInsight.completion.CompletionResultSet
import com.intellij.codeInsight.completion.CompletionType
import com.intellij.codeInsight.completion.PrioritizedLookupElement
import com.intellij.codeInsight.lookup.LookupElementBuilder
import com.intellij.icons.AllIcons
import com.intellij.patterns.PlatformPatterns
import com.intellij.util.ProcessingContext
import java.io.File

/** Offers global composable addresses in `.hy`/`.py` files and hydro.toml options. */
class TeaCompletionContributor : CompletionContributor() {
    init {
        extend(CompletionType.BASIC, PlatformPatterns.psiElement(), object : com.intellij.codeInsight.completion.CompletionProvider<CompletionParameters>() {
            override fun addCompletions(parameters: CompletionParameters, context: ProcessingContext, result: CompletionResultSet) {
                val virtual = parameters.originalFile.virtualFile?.takeIf { it.isInLocalFileSystem } ?: return
                val file = File(virtual.path)
                val document = parameters.editor.document
                val offset = parameters.offset
                val line = document.getLineNumber(offset)
                val lineStart = document.getLineStartOffset(line)
                val prefixText = document.getText(com.intellij.openapi.util.TextRange(lineStart, offset))
                if (file.name == "hydro.toml") {
                    for (item in TeaCompletionData.tomlItems(document.text, line, offset - lineStart)) {
                        val icon = when (item.kind) { "struct" -> AllIcons.Nodes.Class; "module" -> AllIcons.Nodes.Package; "value" -> AllIcons.Nodes.Constant; else -> AllIcons.Nodes.Property }
                        result.addElement(LookupElementBuilder.create(item.insert).withPresentableText(item.label).withTypeText(item.detail, true).withIcon(icon))
                    }
                    return
                }
                if (file.extension != "hy" && file.extension != "py") return
                val root = TeaProjects.findRoot(file) ?: return
                val afterRun = TeaCompletionData.afterRun(prefixText)
                val dotted = result.withPrefixMatcher(prefixText.takeLastWhile { it.isLetterOrDigit() || it == '_' || it == '.' })
                for (c in TeaCompletionData.scanComposables(root)) {
                    for (label in listOfNotNull(c.address, c.short)) {
                        val element = LookupElementBuilder.create(label)
                            .withIcon(AllIcons.Nodes.Function)
                            .withTailText(c.signature, true)
                            .withTypeText(c.file, true)
                        dotted.addElement(PrioritizedLookupElement.withPriority(element, if (afterRun) 100.0 else 0.0))
                    }
                }
            }
        })
    }
}
