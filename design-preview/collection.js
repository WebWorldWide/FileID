// Demo metadata for the browser preview. Image sources are in media/SOURCES.md.
const collection = [
  ["Alpine glow.jpg", 23, "Mountain, Sunrise", "4.8 MB", "Oct 18", "Rose-colored peaks reflected in a quiet mountain lake."],
  ["Morning at camp.heic", 42, "Camping, Forest", "3.2 MB", "Oct 18", "The morning forest seen through the opening of an orange tent."],
  ["Lago di Braies.mov", 21, "Lake, Boat", "84 MB", "Oct 18", "A wooden boat points toward limestone cliffs across a clear lake.", "0:24"],
  ["Summit trail.jpg", 26, "Hiking, Mountain", "5.1 MB", "Oct 18", "A hiker overlooking the valley from a rocky summit."],
  ["After dark.jpg", 11, "Stars, Night", "6.3 MB", "Oct 18", "The Milky Way above a snow-covered mountain."],
  ["Westbound.jpg", 14, "Road trip, Desert", "4.2 MB", "Oct 17", "A yellow van driving between desert cliffs."],
  ["Canyon pass.mp4", 9, "Desert, Highway", "65 MB", "Oct 17", "A stretch of highway through a red rock canyon.", "0:16"],
  ["First light.jpg", 31, "Balloons, Sunrise", "4.7 MB", "Oct 17", "A traveler watches balloons drift across the morning sky."],
  ["Wildflowers.jpg", 16, "Flowers, Meadow", "2.3 MB", "Oct 17", "Red and orange poppies in a sunlit meadow."],
  ["Overnight.jpg", 22, "Camping, Sunset", "3.6 MB", "Oct 17", "A campsite on a hillside in the golden light of sunset."],
  ["Open water.jpg", 13, "Ocean, Waves", "2.8 MB", "Oct 16", "A rolling wave on a blue ocean."],
  ["Manarola.jpg", 36, "Italy, Coast", "3.1 MB", "Oct 16", "Colorful houses overlooking the Italian coast."],
  ["Coastal itinerary.pdf", null, "Travel, Itinerary", "320 KB", "Oct 16", "Coastal itinerary — Take the morning train to Manarola. Walk through the village to the harbor. Meet by the water before sunset."],
  ["Palm beach.jpg", 18, "Palm trees, Beach", "5.2 MB", "Oct 16", "Palm trees leaning toward a bright blue sea."],
  ["Evening tide.mov", 44, "Beach, Sunset", "112 MB", "Oct 16", "A silhouette reflected in the waves at dusk.", "0:38"],
  ["Studio 01.jpg", 30, "Portrait, Studio", "2.9 MB", "Oct 15", "Portrait against a dark studio background."],
  ["Blue hour.jpg", 28, "Portrait, Studio", "3.7 MB", "Oct 15", "A portrait lit in blue and violet."],
  ["Studio 02.jpg", 29, "Portrait, Studio", "4.1 MB", "Oct 15", "A studio portrait with soft side lighting."],
  ["Denim.jpg", 45, "Portrait, Street", "2.6 MB", "Oct 15", "A woman in a denim jacket standing by a blue wall."],
  ["Session notes.txt", null, "Portrait, Notes", "5 KB", "Oct 15", "Studio notes — Select a warm and a cool treatment for the portraits. Export a contact sheet for review."],
  ["Lake crossing.jpg", 10, "Boat, Lake", "4.3 MB", "Oct 14", "A small boat on turquoise water below the cliffs."],
  ["Lake cabin.jpg", 0, "Lake, Cabin", "4.6 MB", "Oct 14", "A lakeside cabin framed by mountain peaks."],
  ["Forest ambience.m4a", null, "Forest, Recording", "16 MB", "Oct 14", "Field recording of birds and wind in the trees.", "3:09"],
  ["Last light.jpg", 34, "Forest, Sunset", "4.7 MB", "Oct 14", "Mountain sunset behind dark evergreen trees."],
  ["Packing list.pdf", null, "Travel, Camping", "85 KB", "Oct 14", "Packing list — Tent, ground sheet, sleeping bag, camp stove, water filter, headlamp, and camera batteries."],
  ["Layers.jpg", 12, "Mountain, Mist", "2.4 MB", "Oct 13", "Layered mountain ridges in pale mist."],
  ["Forest path.jpg", 39, "Forest, Trail", "5.2 MB", "Oct 13", "Light through trees on a woodland trail."],
  ["Daybreak.jpg", 4, "Meadow, Sunrise", "3.8 MB", "Oct 13", "Golden sunrise over a meadow."],
  ["Rolling hills.jpg", 6, "Valley, Mist", "3.3 MB", "Oct 13", "Low clouds across green hills."],
  ["Field notes.jpg", 19, "Coffee, Notebook", "2.2 MB", "Oct 13", "A notebook and coffee on a wooden table."],
  ["Horizon.jpg", 15, "Mountain, Sunset", "4.7 MB", "Oct 12", "The last ray of sun over mountain silhouettes."],
  ["Distant peak.jpg", 32, "Mountain, Snow", "3.7 MB", "Oct 12", "A snow-capped peak against a blue sky."],
  ["Ridge walk.jpg", 3, "Hiking, Valley", "4.2 MB", "Oct 12", "A hiker takes in a mountain valley."],
  ["Sunset timelapse.mp4", 47, "Mountain, Sunset", "96 MB", "Oct 12", "Fading light on mountain ridges.", "0:31"],
  ["Shoreline.jpg", 43, "Beach, Ocean", "4.3 MB", "Oct 11", "Pale waves on an empty beach."],
  ["Alpine glow copy.jpg", 23, "Mountain, Sunrise", "4.8 MB", "Oct 10", "A second copy of the mountain lake photo."],
  ["Boathouse.jpg", 17, "Lake, Boats", "3.8 MB", "Oct 14", "Wooden boats moored by a mountain lake."],
  ["Last rays.mp4", 40, "Mountain, Sunset", "72 MB", "Oct 12", "A second view of the mountains as the sun goes down.", "0:23"],
].map(([name, photo, keywords, size, date, description, duration], id) => {
  const extension = name.split(".").at(-1).toLowerCase();
  const kinds = { mp4: "Videos", mov: "Videos", m4a: "Audio", pdf: "PDFs", txt: "Docs" };
  const kind = kinds[extension] || "Images";
  const source = photo === null ? null : `media/p${String(photo).padStart(2, "0")}.jpg`;
  const folder = id === 35 ? "Downloads" : photo === null ? "Field notes" : "Camera roll";
  return { id, name, source, tags: keywords.split(", "), size, date, description, duration, kind, folder };
});
