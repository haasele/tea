package dev.haasele.tea

import com.intellij.execution.configurations.GeneralCommandLine
import com.intellij.execution.process.KillableColoredProcessHandler
import com.intellij.execution.RunContentExecutor
import com.intellij.execution.util.ExecUtil
import com.intellij.notification.NotificationGroupManager
import com.intellij.notification.NotificationType
import com.intellij.openapi.project.Project
import java.io.File
import java.nio.charset.StandardCharsets

object TeaRunner {
    private val FLAG_VERBS = setOf("infuse", "run", "brew", "build", "steep", "check", "test", "pytest")

    /** argv for a tea subcommand; the semantics flag is added only where tea accepts it. */
    fun args(verb: String, project: TeaProject?, vararg rest: String): List<String> {
        val out = arrayListOf(verb)
        if (project?.hydroSemantics == true && verb in FLAG_VERBS) out += "--use-hydro-semantics"
        out += rest
        return out
    }

    fun commandLine(args: List<String>, workDir: File): GeneralCommandLine =
        GeneralCommandLine(TeaSettings.get().path.ifBlank { "tea" })
            .withParameters(args)
            .withWorkDirectory(workDir)
            .withCharset(StandardCharsets.UTF_8)

    /** Runs tea in the Run tool window. */
    fun runInConsole(project: Project, title: String, args: List<String>, workDir: File) {
        try {
            val handler = KillableColoredProcessHandler(commandLine(args, workDir))
            RunContentExecutor(project, handler)
                .withTitle(title)
                .withRerun { runInConsole(project, title, args, workDir) }
                .run()
        } catch (error: Exception) {
            notifyMissing(project, error.message ?: "tea could not be started")
        }
    }

    /** Runs `tea` to completion and returns stderr (used for `check --json`). */
    fun capture(args: List<String>, workDir: File, timeoutMs: Int = 60_000): Pair<Int, String>? {
        return try {
            val output = ExecUtil.execAndGetOutput(commandLine(args, workDir), timeoutMs)
            output.exitCode to output.stderr
        } catch (_: Exception) {
            null
        }
    }

    fun version(): String? {
        val out = try {
            ExecUtil.execAndGetOutput(commandLine(listOf("--version"), File(".")), 10_000)
        } catch (_: Exception) {
            return null
        }
        if (out.exitCode != 0) return null
        return out.stdout.trim().split(Regex("\\s+")).lastOrNull()
    }

    fun notifyMissing(project: Project?, detail: String) {
        NotificationGroupManager.getInstance().getNotificationGroup("Tea")
            .createNotification(
                "tea not found",
                "$detail. Install tea (https://github.com/haasele/tea) or set the path under Settings | Tools | Tea & Hydro.",
                NotificationType.WARNING,
            )
            .notify(project)
    }
}
