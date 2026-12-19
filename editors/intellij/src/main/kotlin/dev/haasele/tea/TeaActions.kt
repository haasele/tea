package dev.haasele.tea

import com.intellij.openapi.actionSystem.ActionUpdateThread
import com.intellij.openapi.actionSystem.AnAction
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.actionSystem.CommonDataKeys
import com.intellij.openapi.fileEditor.FileDocumentManager
import com.intellij.openapi.fileEditor.OpenFileDescriptor
import com.intellij.openapi.project.DumbAwareAction
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.popup.JBPopupFactory
import com.intellij.openapi.vfs.LocalFileSystem
import java.io.File

/** Menu and editor actions. The nested classes are referenced from plugin.xml. */
class TeaActions private constructor() {
    abstract class Base : DumbAwareAction() {
        override fun getActionUpdateThread() = ActionUpdateThread.BGT

        protected fun projectOf(e: AnActionEvent): Project? = e.project

        /** The edited file or the first project folder. */
        protected fun fileOf(e: AnActionEvent): File? =
            e.getData(CommonDataKeys.VIRTUAL_FILE)?.takeIf { it.isInLocalFileSystem }?.path?.let(::File)

        protected fun rootOf(e: AnActionEvent): File? {
            fileOf(e)?.let { f -> TeaProjects.findRoot(f)?.let { return it } }
            return e.project?.basePath?.let(::File)
        }
    }

    abstract class FileVerb(private val verb: String) : Base() {
        override fun update(e: AnActionEvent) {
            val file = fileOf(e)
            e.presentation.isEnabledAndVisible = e.project != null && file != null && file.extension in setOf("py", "hy")
        }

        override fun actionPerformed(e: AnActionEvent) {
            val project = projectOf(e) ?: return
            val file = fileOf(e) ?: return
            FileDocumentManager.getInstance().saveAllDocuments()
            val teaProject = TeaProjects.forFile(file)
            val workDir = teaProject?.root ?: file.parentFile
            TeaRunner.runInConsole(project, "tea $verb ${file.name}", TeaRunner.args(verb, teaProject, file.path), workDir)
        }
    }

    abstract class ProjectVerb(private val verb: String, private vararg val rest: String) : Base() {
        override fun update(e: AnActionEvent) {
            e.presentation.isEnabled = e.project != null
        }

        override fun actionPerformed(e: AnActionEvent) {
            val project = projectOf(e) ?: return
            val root = rootOf(e) ?: return
            FileDocumentManager.getInstance().saveAllDocuments()
            val teaProject = TeaProjects.forFile(root)
            TeaRunner.runInConsole(project, "tea $verb", TeaRunner.args(verb, teaProject, *rest), root)
        }
    }

    class Infuse : FileVerb("infuse")
    class Brew : FileVerb("brew")
    class Steep : FileVerb("steep")
    class Check : FileVerb("check")
    class Test : ProjectVerb("test")
    class Pytest : ProjectVerb("pytest")
    class Fmt : ProjectVerb("fmt")
    class Lint : ProjectVerb("lint", ".")
    class Sync : ProjectVerb("sync")
    class Doctor : ProjectVerb("doctor")

    class RunTarget : Base() {
        override fun update(e: AnActionEvent) {
            val root = rootOf(e)
            e.presentation.isEnabledAndVisible = e.project != null && root != null && File(root, "hydro.toml").isFile
        }

        override fun actionPerformed(e: AnActionEvent) {
            val project = projectOf(e) ?: return
            val root = rootOf(e) ?: return
            val teaProject = TeaProjects.forFile(File(root, "hydro.toml")) ?: return
            val targets = teaProject.config.targets
            val labels = if (targets.isEmpty()) listOf("(application entry) ${teaProject.config.entry}")
            else targets.map { "${it.name}  ·  ${it.mode}  ·  ${it.entry}" }
            JBPopupFactory.getInstance().createPopupChooserBuilder(labels)
                .setTitle("Run hydro.toml target")
                .setItemChosenCallback { chosen ->
                    val index = labels.indexOf(chosen)
                    val target = targets.getOrNull(index)
                    val verb = if (target?.mode == "brew") "brew" else "infuse"
                    FileDocumentManager.getInstance().saveAllDocuments()
                    val rest = if (target != null) arrayOf(target.name) else emptyArray()
                    TeaRunner.runInConsole(project, "tea $verb ${target?.name ?: ""}".trim(), TeaRunner.args(verb, teaProject, *rest), teaProject.root)
                }
                .createPopup()
                .showCenteredInCurrentWindow(project)
        }
    }

    class Graph : Base() {
        override fun update(e: AnActionEvent) {
            val root = rootOf(e)
            e.presentation.isEnabledAndVisible = e.project != null && root != null && File(root, "hydro.toml").isFile
        }

        override fun actionPerformed(e: AnActionEvent) {
            val project = projectOf(e) ?: return
            val root = rootOf(e) ?: return
            val graph = File(root, ".hydro/graphs/dependencies.mmd")
            if (!graph.isFile) {
                val teaProject = TeaProjects.forFile(root)
                val entry = teaProject?.config?.entry?.replace('.', '/')
                val source = listOf(".hy", ".py").map { File(root, "$entry$it") }.firstOrNull { it.isFile }
                if (source != null) TeaRunner.capture(TeaRunner.args("check", teaProject, source.path), root)
            }
            val virtual = LocalFileSystem.getInstance().refreshAndFindFileByIoFile(graph)
            if (virtual != null) OpenFileDescriptor(project, virtual).navigate(true)
        }
    }
}
