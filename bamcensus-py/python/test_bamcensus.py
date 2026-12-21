from pathlib import Path
import unittest
from unittest.mock import patch

try:
    import geopandas as gpd
    import shapely
    from shapely.geometry import MultiPolygon, Polygon, box

    HAS_GEO = True
except ImportError:
    gpd = None
    shapely = None
    MultiPolygon = None
    Polygon = None
    box = None
    HAS_GEO = False

import bamcensus
from bamcensus import _internal, _normalize_kwargs, _normalize_polygon


class TestBamcensusPythonAdapter(unittest.TestCase):
    @unittest.skipUnless(HAS_GEO, "requires bamcensus[geo]")
    def test_normalize_shapely_polygon_and_multipolygon(self):
        poly = box(-105.0, 39.7, -104.9, 39.8)
        wkt_str = _normalize_polygon(poly)
        self.assertTrue(wkt_str.startswith("POLYGON"))

        mpoly = MultiPolygon([poly, box(-104.8, 39.7, -104.7, 39.8)])
        mwkt_str = _normalize_polygon(mpoly)
        self.assertTrue(mwkt_str.startswith("MULTIPOLYGON"))

    @unittest.skipUnless(HAS_GEO, "requires bamcensus[geo]")
    def test_normalize_geodataframe_reprojects_and_unions(self):
        poly1 = box(-105.0, 39.7, -104.95, 39.8)
        poly2 = box(-104.95, 39.7, -104.9, 39.8)
        gdf_4326 = gpd.GeoDataFrame({"id": [1, 2]}, geometry=[poly1, poly2], crs="EPSG:4326")
        gdf_3857 = gdf_4326.to_crs("EPSG:3857")

        wkt_reprojected = _normalize_polygon(gdf_3857)
        parsed = shapely.from_wkt(wkt_reprojected)
        minx, miny, maxx, maxy = parsed.bounds
        self.assertAlmostEqual(minx, -105.0, places=4)
        self.assertAlmostEqual(maxx, -104.9, places=4)
        self.assertAlmostEqual(miny, 39.7, places=4)
        self.assertAlmostEqual(maxy, 39.8, places=4)

    @unittest.skipUnless(HAS_GEO, "requires bamcensus[geo]")
    def test_normalize_geojson_dict_and_feature_collection(self):
        poly = box(-105.0, 39.7, -104.9, 39.8)
        geom_dict = shapely.geometry.mapping(poly)
        self.assertTrue(_normalize_polygon(geom_dict).startswith("POLYGON"))

        fc = {
            "type": "FeatureCollection",
            "features": [
                {"type": "Feature", "properties": {}, "geometry": geom_dict},
            ],
        }
        self.assertTrue(_normalize_polygon(fc).startswith("POLYGON"))

    def test_normalize_string_and_pathlike_passthrough(self):
        raw_wkt = "POLYGON ((-105 39, -104 39, -104 40, -105 40, -105 39))"
        self.assertEqual(_normalize_polygon(raw_wkt), raw_wkt)
        p = Path("/tmp/study_area.geojson")
        self.assertEqual(_normalize_polygon(p), "/tmp/study_area.geojson")

    def test_normalize_kwargs_geoids_lists_and_mutual_exclusion(self):
        normalized = _normalize_kwargs(
            {
                "geoids": ["08031", "08059"],
                "acs_query": ["NAME", "B01001_001E"],
                "acs_token": None,
            }
        )
        self.assertEqual(normalized["geoids"], "08031,08059")
        self.assertEqual(normalized["acs_query"], "NAME,B01001_001E")
        self.assertNotIn("acs_token", normalized)

        with self.assertRaises(ValueError):
            _normalize_kwargs(
                {
                    "geoids": "08031",
                    "polygon": "POLYGON ((-105 39.7, -104.9 39.7, -104.9 39.8, -105 39.8, -105 39.7))",
                }
            )

    def test_resolve_geoids_list_mode_without_geo_deps(self):
        raw_wkt = "POLYGON ((-105 39.7, -104.9 39.7, -104.9 39.8, -105 39.8, -105 39.7))"
        with patch.object(_internal, "_require_api") as mock_api:
            mock_api.return_value.resolve_geoids_python.return_value = [
                "08031000100",
                "08031000200",
            ]
            ids = bamcensus.resolve_geoids(2020, raw_wkt, "census_tract")
            self.assertEqual(ids, ["08031000100", "08031000200"])

    @unittest.skipUnless(HAS_GEO, "requires bamcensus[geo]")
    def test_resolve_geoids_wrappers(self):
        poly = box(-105.0, 39.7, -104.9, 39.8)
        with patch.object(_internal, "_require_api") as mock_api:
            mock_api.return_value.resolve_geoids_python.return_value = [
                "08031000100",
                "08031000200",
            ]
            ids = bamcensus.resolve_geoids(2020, poly, "census_tract")
            self.assertEqual(ids, ["08031000100", "08031000200"])

            mock_api.return_value.resolve_geoids_python.return_value = [
                {"geoid": "08031000100", "geometry": poly.wkt}
            ]
            gdf = bamcensus.resolve_geoids(
                2020, poly, "census_tract", include_geometry=True
            )
            self.assertIsInstance(gdf, gpd.GeoDataFrame)
            self.assertEqual(len(gdf), 1)
            self.assertEqual(gdf.iloc[0]["geoid"], "08031000100")
            self.assertEqual(gdf.crs.to_epsg(), 4326)

    @unittest.skipUnless(HAS_GEO, "requires bamcensus[geo]")
    def test_wac_wrapper_preserves_source_years(self):
        poly = box(-105.0, 39.7, -104.9, 39.8)
        with patch.object(_internal, "_require_api") as mock_api:
            mock_api.return_value.run_wac_tiger_python.return_value = [
                {"geoid": "02001", "segment": "C000", "value": 10,
                 "geometry": poly.wkt, "source_year": 2016},
                {"geoid": "08031", "segment": "C000", "value": 20,
                 "geometry": poly.wkt, "source_year": 2020},
            ]
            result = bamcensus.run_wac_tiger(
                2020, geoids="02,08", fallback_policy="try_4_years_back"
            )
            self.assertIsInstance(result, gpd.GeoDataFrame)
            self.assertEqual(result["source_year"].tolist(), [2016, 2020])
            self.assertEqual(result.crs.to_epsg(), 4326)

    @unittest.skipUnless(HAS_GEO, "requires bamcensus[geo]")
    def test_rac_and_od_wrappers(self):
        poly = box(-105.0, 39.7, -104.9, 39.8)
        with patch.object(_internal, "_require_api") as mock_api:
            mock_api.return_value.run_rac_tiger_python.return_value = [
                {
                    "geoid": "08031",
                    "segment": "C000",
                    "value": 30,
                    "geometry": poly.wkt,
                    "source_year": 2020,
                }
            ]
            rac_df = bamcensus.run_rac_tiger(2020, geoids="08", rac_segments=["C000"])
            self.assertIsInstance(rac_df, gpd.GeoDataFrame)
            self.assertEqual(rac_df["value"].tolist(), [30])

            mock_api.return_value.run_od_tiger_python.return_value = [
                {
                    "origin": "08059",
                    "destination": "08031",
                    "segment": "S000",
                    "value": 12,
                    "origin_geometry": poly.wkt,
                    "destination_geometry": poly.wkt,
                    "source_year": 2020,
                }
            ]
            od_df = bamcensus.run_od_tiger(
                2020, geoids="08", od_segments=["S000"], join="both"
            )
            self.assertIsInstance(od_df, gpd.GeoDataFrame)
            self.assertEqual(od_df["origin"].tolist(), ["08059"])
            self.assertEqual(od_df["destination"].tolist(), ["08031"])

    def test_acs_variable_search_and_validation_wrappers(self):
        with patch.object(_internal, "_require_api") as mock_api:
            mock_api.return_value.search_acs_variables_python.return_value = [
                {
                    "name": "B01001_001E",
                    "label": "Estimate!!Total:",
                    "concept": "Sex by Age",
                    "group": "B01001",
                    "predicate_type": "int",
                }
            ]
            hits = bamcensus.search_acs_variables(2023, "Sex by Age", acs_type="five_year", limit=10)
            self.assertEqual(len(hits), 1)
            self.assertEqual(hits[0]["name"], "B01001_001E")
            mock_api.return_value.search_acs_variables_python.assert_called_once_with(
                2023, "Sex by Age", "five_year", 10, None, None, None, None, None
            )

            bamcensus.validate_acs_variables(2023, "NAME, B01001_001E", acs_type="acs5")
            mock_api.return_value.validate_acs_variables_python.assert_called_once_with(
                2023, ["NAME", "B01001_001E"], "acs5", None, None, None, None, None
            )

            bamcensus.validate_acs_variables(
                2023,
                ["NAME", "B01001_001E"],
                cache_policy="refresh",
                cache_dir=Path("/tmp/bamcensus-cache"),
                max_age_secs=3600,
                max_retries=2,
            )
            mock_api.return_value.validate_acs_variables_python.assert_called_with(
                2023,
                ["NAME", "B01001_001E"],
                "five_year",
                None,
                "refresh",
                "/tmp/bamcensus-cache",
                3600,
                2,
            )

    @unittest.skipUnless(HAS_GEO, "requires bamcensus[geo]")
    def test_parity_options_forwarded_to_native_api(self):
        poly = box(-105.0, 39.7, -104.9, 39.8)
        with patch.object(_internal, "_require_api") as mock_api:
            mock_api.return_value.run_wac_tiger_python.return_value = [
                {"geoid": "08", "segment": "C000", "value": 1, "geometry": poly.wkt}
            ]
            bamcensus.run_wac_tiger(2020, geoids="08", strict=True, max_retries=5)
            mock_api.return_value.run_wac_tiger_python.assert_called_once_with(
                2020, geoids="08", strict=True, max_retries=5
            )

            mock_api.return_value.run_acs_tiger_python.return_value = [
                {"geoid": "08", "name": "B01001_001E", "value": "10", "geometry": poly.wkt}
            ]
            bamcensus.run_acs_tiger(
                2020,
                geoids="08",
                base_url="https://example.test/data",
                max_retries=2,
            )
            mock_api.return_value.run_acs_tiger_python.assert_called_once_with(
                2020, geoids="08", base_url="https://example.test/data", max_retries=2
            )

            mock_api.return_value.resolve_geoids_python.return_value = []
            bamcensus.resolve_geoids(
                2020,
                poly,
                "census_tract",
                max_concurrency=4,
                max_retries=1,
            )
            mock_api.return_value.resolve_geoids_python.assert_called_once_with(
                2020,
                poly.wkt,
                "census_tract",
                "intersects",
                None,
                False,
                False,
                4,
                1,
            )

    def test_public_all_exports(self):
        expected = {
            "run_wac_tiger",
            "run_rac_tiger",
            "run_od_tiger",
            "run_acs_tiger",
            "search_acs_variables",
            "validate_acs_variables",
            "resolve_geoids",
        }
        self.assertEqual(set(bamcensus.__all__), expected)
        for name in expected:
            self.assertTrue(hasattr(bamcensus, name), f"missing export {name}")


if __name__ == "__main__":
    unittest.main()
