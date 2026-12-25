package app.syzygy

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.material3.LocalContentColor
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.node.CompositionLocalConsumerModifierNode
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.currentValueOf
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

private const val FOCUSED = 0.55f

data object Glow : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = GlowNode(interactionSource)
}

private class GlowNode(
    private val source: InteractionSource,
) : Modifier.Node(),
    DrawModifierNode,
    CompositionLocalConsumerModifierNode {
    private val strength = Animatable(0f)
    private var finger = Offset.Unspecified

    override fun onAttach() {
        coroutineScope.launch {
            var rest = 0f
            var motion: Job? = null

            fun fade() {
                val rise = motion
                motion =
                    launch {
                        rise?.join()
                        strength.animateTo(rest, tween(400))
                    }
            }

            source.interactions.collect { interaction ->
                when (interaction) {
                    is PressInteraction.Press -> {
                        finger = interaction.pressPosition
                        motion?.cancel()
                        motion = launch { strength.animateTo(1f, tween(90)) }
                    }
                    is PressInteraction.Release, is PressInteraction.Cancel -> fade()
                    is FocusInteraction.Focus -> {
                        rest = FOCUSED
                        fade()
                    }
                    is FocusInteraction.Unfocus -> {
                        rest = 0f
                        fade()
                    }
                }
            }
        }
    }

    override fun ContentDrawScope.draw() {
        if (strength.value > 0) {
            val ink = currentValueOf(LocalContentColor)
            val color = if (ink.luminance() < 0.1f) Color.White.copy(alpha = 0.7f) else ink.copy(alpha = 0.36f)
            val centre = finger.takeIf { it.isSpecified } ?: center
            val radius = 64.dp.toPx() * (0.6f + 0.4f * strength.value)
            val light = Brush.radialGradient(listOf(color.copy(alpha = color.alpha * strength.value), Color.Transparent), centre, radius)
            drawCircle(light, radius, centre)
        }
        drawContent()
    }
}
