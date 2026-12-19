package dev.haasele.tea

import com.intellij.openapi.options.BoundConfigurable
import com.intellij.openapi.ui.DialogPanel
import com.intellij.ui.dsl.builder.bindSelected
import com.intellij.ui.dsl.builder.bindText
import com.intellij.ui.dsl.builder.panel
import com.intellij.ui.dsl.builder.bindItem
import com.intellij.ui.dsl.builder.columns
import com.intellij.ui.dsl.builder.COLUMNS_LARGE

class TeaConfigurable : BoundConfigurable("Tea & Hydro") {
    override fun createPanel(): DialogPanel {
        val state = TeaSettings.get()
        return panel {
            row("tea executable:") {
                textField().columns(COLUMNS_LARGE).bindText(state::path)
                    .comment("Name on PATH or an absolute path.")
            }
            row("Hydro Semantics:") {
                comboBox(listOf("auto", "on", "off")).bindItem({ state.hydroSemantics }, { state.hydroSemantics = it ?: "auto" })
                    .comment("auto detects <code>semantics = \"hydro\"</code> in the nearest hydro.toml.")
            }
            row {
                checkBox("Show tea check diagnostics in the editor").bindSelected(state::checkEnabled)
            }
        }
    }
}
