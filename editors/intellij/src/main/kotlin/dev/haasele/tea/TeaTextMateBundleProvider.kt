package dev.haasele.tea

import com.intellij.openapi.application.PathManager
import org.jetbrains.plugins.textmate.api.TextMateBundleProvider
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption

/** Provides the Hydro TextMate bundle (grammar for `.hy`: Python plus the `run` keyword). */
class TeaTextMateBundleProvider : TextMateBundleProvider {
    override fun getBundles(): List<TextMateBundleProvider.PluginBundle> {
        val target: Path = Path.of(PathManager.getSystemPath(), "tea-hydro", "bundle")
        for (resource in RESOURCES) {
            val stream = javaClass.classLoader.getResourceAsStream("bundle/$resource") ?: continue
            val destination = target.resolve(resource)
            Files.createDirectories(destination.parent)
            stream.use { Files.copy(it, destination, StandardCopyOption.REPLACE_EXISTING) }
        }
        return listOf(TextMateBundleProvider.PluginBundle("Hydro", target))
    }

    private companion object {
        val RESOURCES = listOf("package.json", "language-configuration.json", "syntaxes/hydro.tmLanguage.json")
    }
}
