package dev.haasele.tea

import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.components.PersistentStateComponent
import com.intellij.openapi.components.Service
import com.intellij.openapi.components.State
import com.intellij.openapi.components.Storage

@Service(Service.Level.APP)
@State(name = "TeaSettings", storages = [Storage("tea-hydro.xml")])
class TeaSettings : PersistentStateComponent<TeaSettings.Data> {
    data class Data(
        var path: String = "tea",
        /** auto: detect from hydro.toml; on/off: force. */
        var hydroSemantics: String = "auto",
        var checkEnabled: Boolean = true,
    )

    private var data = Data()

    override fun getState(): Data = data

    override fun loadState(state: Data) {
        data = state
    }

    companion object {
        fun get(): Data = ApplicationManager.getApplication().getService(TeaSettings::class.java).state
    }
}
