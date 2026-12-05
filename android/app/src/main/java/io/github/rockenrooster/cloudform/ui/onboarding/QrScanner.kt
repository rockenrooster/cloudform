package io.github.rockenrooster.cloudform.ui.onboarding

import android.os.Handler
import android.os.Looper
import android.util.Size
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import java.util.concurrent.Executors

/**
 * The picture the code is read from: 1280×960 where the camera has it. At 640×480 (CameraX's
 * default) a code on a PC screen gets only a few pixels per square unless the phone is held so
 * close that it can't focus.
 */
private val ANALYSIS_SIZE = Size(1280, 960)

/**
 * CameraX preview + ZXing (no Play services). Calls `onCode` on the main thread with each decoded QR
 * text. [torch] lights the scene, on a phone with a light: [onTorchAvailable] says whether it has one.
 * Tapping the picture focuses there.
 */
@Composable
fun QrScanner(onCode: (String) -> Unit, modifier: Modifier = Modifier, torch: Boolean = false, onTorchAvailable: (Boolean) -> Unit = {}) {
    val ctx = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val callback = rememberUpdatedState(onCode)
    val executor = remember { Executors.newSingleThreadExecutor() }
    val reader = remember {
        MultiFormatReader().apply {
            setHints(
                mapOf(
                    DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
                    // A slower, finer search: a code at an angle or a little soft still reads.
                    DecodeHintType.TRY_HARDER to true,
                ),
            )
        }
    }
    val main = remember { Handler(Looper.getMainLooper()) }
    var camera by remember { mutableStateOf<Camera?>(null) }
    var previewView by remember { mutableStateOf<PreviewView?>(null) }
    val torchAvailable = rememberUpdatedState(onTorchAvailable)
    LaunchedEffect(camera, torch) { camera?.cameraControl?.enableTorch(torch) }
    AndroidView(
        // Tap to focus: autofocus can settle on the screen's edge or the room behind it. A tap, not
        // any touch, so a drag here still scrolls the page.
        modifier = modifier.pointerInput(Unit) {
            detectTapGestures { at ->
                val point = previewView?.meteringPointFactory?.createPoint(at.x, at.y) ?: return@detectTapGestures
                camera?.cameraControl?.startFocusAndMetering(FocusMeteringAction.Builder(point).build())
            }
        },
        factory = { c ->
            PreviewView(c).also { view ->
                previewView = view
                val future = ProcessCameraProvider.getInstance(c)
                future.addListener({
                    val provider = future.get()
                    val preview = Preview.Builder().build().also { it.setSurfaceProvider(view.surfaceProvider) }
                    val analysis = ImageAnalysis.Builder()
                        .setResolutionSelector(
                            ResolutionSelector.Builder()
                                .setAspectRatioStrategy(AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY)
                                .setResolutionStrategy(
                                    ResolutionStrategy(ANALYSIS_SIZE, ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER),
                                )
                                .build(),
                        )
                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                        .build()
                    analysis.setAnalyzer(executor) { image ->
                        val text = try {
                            decode(image, reader)
                        } finally {
                            image.close() // always, or no more pictures come
                        }
                        if (text != null) main.post { callback.value(text) }
                    }
                    runCatching {
                        provider.unbindAll()
                        provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis).also {
                            camera = it
                            torchAvailable.value(it.cameraInfo.hasFlashUnit())
                        }
                    }
                }, ContextCompat.getMainExecutor(c))
            }
        },
    )
    DisposableEffect(Unit) {
        onDispose {
            runCatching { ProcessCameraProvider.getInstance(ctx).get().unbindAll() }
            executor.shutdown()
        }
    }
}

private fun decode(image: ImageProxy, reader: MultiFormatReader): String? {
    val plane = image.planes[0] // Y plane is enough for QR
    val buf = plane.buffer
    val data = ByteArray(buf.remaining()).also(buf::get)
    val source = PlanarYUVLuminanceSource(data, plane.rowStride, image.height, 0, 0, image.width, image.height, false)
    return try {
        reader.decodeWithState(BinaryBitmap(HybridBinarizer(source))).text
    } catch (_: NotFoundException) {
        null
    } catch (_: RuntimeException) {
        null // a damaged picture: the next one comes in a moment
    } finally {
        reader.reset()
    }
}
