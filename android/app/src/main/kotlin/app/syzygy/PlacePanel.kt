package app.syzygy

import android.content.Context
import android.content.res.Resources
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.syzygy.engine.Cities
import app.syzygy.engine.City
import app.syzygy.engine.Place
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.text.NumberFormat
import java.time.ZoneId
import java.util.Locale
import kotlin.math.abs

private val COORDINATES =
    Regex(
        """([-\u2212+]?[0-9]{1,3}(?:[.,][0-9]+)?)\s*°?\s*([NSEW]?)(?:\s*[,;]\s*|\s+)([-\u2212+]?[0-9]{1,3}(?:[.,][0-9]+)?)\s*°?\s*([NSEW]?)""",
        RegexOption.IGNORE_CASE,
    )

fun coordinatesIn(text: String): Place? {
    val (first, firstSide, second, secondSide) = COORDINATES.matchEntire(text.trim())?.destructured ?: return null
    val sides = (firstSide + secondSide).uppercase()
    if (sides.isNotEmpty() && (first + second).any { it in "-\u2212+" }) return null
    val degrees = { number: String, side: String ->
        val value = number.replace(',', '.').replace('\u2212', '-').toDouble()
        if (side.uppercase() in listOf("S", "W")) -value else value
    }
    val one = degrees(first, firstSide)
    val other = degrees(second, secondSide)
    return when {
        sides.isEmpty() || Regex("[NS][EW]").matches(sides) -> placeOf(one, other)
        Regex("[EW][NS]").matches(sides) -> placeOf(other, one)
        else -> null
    }
}

fun coordinatesText(
    resources: Resources,
    place: Place,
): String {
    val directions = resources.getStringArray(R.array.compass_letters)
    val number = NumberFormat.getInstance(resources.configuration.locales[0]).apply { maximumFractionDigits = 4 }
    return resources.getString(
        R.string.coordinates,
        number.format(abs(place.latitudeDeg)),
        directions[if (place.latitudeDeg < 0) 4 else 0],
        number.format(abs(place.longitudeEastDeg)),
        directions[if (place.longitudeEastDeg < 0) 6 else 2],
    )
}

fun placeName(
    resources: Resources,
    saved: SavedPlace,
): String = saved.name ?: coordinatesText(resources, saved.place)

fun openCities(context: Context): Cities = Cities.open(context.assets.open("cities.syzp").use { it.readBytes() })

data class FoundPlaces(
    val spot: SavedPlace?,
    val cities: List<City>,
)

private fun Cities.prepareSearch() {
    search("a")
}

private fun Cities.find(text: String): FoundPlaces? {
    if (text.isBlank()) return null
    val spot = coordinatesIn(text) ?: return FoundPlaces(null, search(text.encodeToByteArray().decodeToString()))
    return FoundPlaces(SavedPlace(spot, near(spot)?.name, zoneOf(timeZone(spot)), chosen = true), emptyList())
}

@Composable
fun PlacePanel(
    @StringRes notice: Int?,
    onUseLocation: () -> Unit,
    onPlace: (SavedPlace) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var text by rememberSaveable { mutableStateOf("") }
    var found by remember { mutableStateOf<FoundPlaces?>(null) }
    val context = LocalContext.current
    LaunchedEffect(context) {
        withContext(Dispatchers.Default) {
            openCities(context).use { cities ->
                cities.prepareSearch()
                snapshotFlow { text }.collect { found = cities.find(it) }
            }
        }
    }
    PlaceChoices(text, found, notice, { text = it }, onUseLocation, onPlace, onClose, modifier)
}

@Composable
private fun PlaceChoices(
    text: String,
    found: FoundPlaces?,
    @StringRes notice: Int?,
    onText: (String) -> Unit,
    onUseLocation: () -> Unit,
    onPlace: (SavedPlace) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val resources = LocalResources.current
    Column(modifier) {
        SearchField(text, onText, R.string.search_for_a_city, onClose)
        PanelRow(stringResource(R.string.use_my_location), stringResource(R.string.use_my_location_details), onUseLocation)
        if (notice != null) Notice(notice)
        if (found == null) return@Column
        found.spot?.let { spot ->
            val details = spot.name?.let { stringResource(R.string.place_near, it) } ?: stringResource(R.string.place_spot)
            PanelRow(coordinatesText(resources, spot.place), details, { onPlace(spot) })
        }
        for (city in found.cities) {
            PanelRow(
                title = city.name,
                details = areaText(city),
                onClick = { onPlace(SavedPlace(city.place, city.name, zoneOf(city.timeZone), chosen = true)) },
            )
        }
        if (found.spot == null && found.cities.isEmpty()) Notice(R.string.search_none)
    }
}

@Composable
private fun areaText(city: City): String {
    val locale = LocalConfiguration.current.locales[0]
    val country =
        Locale
            .Builder()
            .setRegion(city.countryCode)
            .build()
            .getDisplayCountry(locale)
    val region = city.region ?: return country
    return stringResource(R.string.place_area, region, country)
}

@Composable
fun Notice(
    @StringRes text: Int,
    modifier: Modifier = Modifier,
) {
    Text(
        text = stringResource(text),
        modifier = modifier.padding(vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
        style = MaterialTheme.typography.bodyLarge,
    )
}

@Composable
private fun PlacePreview(
    text: String,
    found: FoundPlaces?,
    notice: Int? = null,
    night: Boolean = false,
) {
    SyzygyTheme(night) { Surface { PlaceChoices(text, found, notice, {}, {}, {}, {}) } }
}

private val previewCities =
    listOf(
        City("London", "England", "GB", Place(51.51, -0.13), "Europe/London", 8_961_989u),
        City("London", "Ontario", "CA", Place(42.98, -81.23), "America/Toronto", 346_765u),
    )

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun CitiesPreview() {
    PlacePreview("london", FoundPlaces(null, previewCities))
}

@Preview
@Composable
private fun CitiesNightPreview() {
    PlacePreview("london", FoundPlaces(null, previewCities), night = true)
}

@Preview
@Composable
private fun SpotPreview() {
    PlacePreview("-6.2, 106.8", FoundPlaces(SavedPlace(Place(-6.2, 106.8), "Jakarta", ZoneId.of("Asia/Jakarta"), true), emptyList()))
}

@Preview
@Composable
private fun RefusedLocationPreview() {
    PlacePreview("", null, R.string.location_refused)
}
