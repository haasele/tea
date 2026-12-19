package dev.haasele.tea

import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.fileEditor.FileEditorManagerEvent
import com.intellij.openapi.fileEditor.FileEditorManagerListener
import com.intellij.openapi.project.Project
import com.intellij.openapi.wm.StatusBar
import com.intellij.openapi.wm.StatusBarWidget
import com.intellij.openapi.wm.StatusBarWidgetFactory
import com.intellij.openapi.wm.impl.status.EditorBasedWidget
import com.intellij.util.Consumer
import java.awt.event.MouseEvent
import java.io.File

class TeaStatusBarWidgetFactory : StatusBarWidgetFactory {
    override fun getId(): String = ID
    override fun getDisplayName(): String = "Tea & Hydro"
    override fun isAvailable(project: Project): Boolean = true
    override fun createWidget(project: Project): StatusBarWidget = TeaStatusBarWidget(project)

    companion object {
        const val ID = "dev.haasele.tea.status"
    }
}

/** Shows `Hydro · <layer>` for files of a Hydro Semantics project, `tea <version>` otherwise. */
class TeaStatusBarWidget(project: Project) : EditorBasedWidget(project), StatusBarWidget.TextPresentation {
    @Volatile private var version: String? = null
    @Volatile private var probed = false

    override fun ID(): String = TeaStatusBarWidgetFactory.ID
    override fun getPresentation(): StatusBarWidget.WidgetPresentation = this
    override fun getAlignment(): Float = 0f

    private fun current(): File? =
        FileEditorManager.getInstance(project).selectedFiles.firstOrNull()?.takeIf { it.isInLocalFileSystem }?.path?.let(::File)

    override fun getText(): String {
        if (!probed) {
            probed = true
            Thread { version = TeaRunner.version(); myStatusBar?.updateWidget(ID()) }.start()
            return "tea …"
        }
        val tea = version ?: return "tea not found"
        val file = current() ?: return "tea $tea"
        val project = TeaProjects.forFile(file)
        if (project != null && project.hydroSemantics) {
            val layer = TeaProjects.layerOf(project.root, file)
            return "Hydro" + (layer?.let { " · $it" } ?: "")
        }
        return "tea $tea"
    }

    override fun getTooltipText(): String? {
        val file = current()
        val project = file?.let(TeaProjects::forFile)
        return when {
            version == null -> "tea was not found; set the path under Settings | Tools | Tea & Hydro"
            project != null && project.hydroSemantics -> "tea $version · Hydro Semantics" + (project.config.name.takeIf { it.isNotEmpty() }?.let { " · $it" } ?: "")
            else -> "tea $version"
        }
    }

    override fun getClickConsumer(): Consumer<MouseEvent>? = Consumer {
        val manager = com.intellij.openapi.actionSystem.ActionManager.getInstance()
        val group = manager.getAction("Tea.Menu") as? com.intellij.openapi.actionSystem.ActionGroup ?: return@Consumer
        com.intellij.openapi.ui.popup.JBPopupFactory.getInstance()
            .createActionGroupPopup("Tea", group, com.intellij.ide.DataManager.getInstance().getDataContext(it.component),
                com.intellij.openapi.ui.popup.JBPopupFactory.ActionSelectionAid.SPEEDSEARCH, false)
            .showInCenterOf(it.component)
    }

    override fun registerCustomListeners(connection: com.intellij.util.messages.MessageBusConnection) {
        connection.subscribe(FileEditorManagerListener.FILE_EDITOR_MANAGER, object : FileEditorManagerListener {
            override fun selectionChanged(event: FileEditorManagerEvent) {
                myStatusBar?.updateWidget(ID())
            }
        })
    }
}
