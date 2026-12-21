from __future__ import annotations

from typing import TYPE_CHECKING, Any, Optional, Union

from . import _internal

if TYPE_CHECKING:
    import geopandas as gpd
    import pandas as pd


def resolve_geoids(
    year: int,
    polygon: Any,
    output_resolution: str,
    spatial_predicate: str = "intersects",
    min_overlap: Optional[float] = None,
    include_geometry: bool = False,
    keep_tiger_fields: bool = False,
    max_concurrency: Optional[int] = None,
    max_retries: Optional[int] = None,
) -> Union[list[str], pd.DataFrame, gpd.GeoDataFrame]:
    """Resolve a polygon directly to matching TIGER/Line GEOIDs.

    Args:
        year: TIGER/Line vintage year.
        polygon: Study area polygon as WKT/GeoJSON/file path, Shapely geometry, GeoDataFrame/GeoSeries, or GeoJSON mapping.
        output_resolution: Target ``GeoidType`` (``"state"``, ``"county"``, ``"county_subdivision"``, ``"place"``, ``"census_tract"``, ``"block_group"``, ``"block"``).
        spatial_predicate: Spatial predicate: ``"intersects"`` (default), ``"centroid_within"``, ``"within"``, or ``"area_overlap:<fraction>"``.
        min_overlap: Overlap fraction in ``(0, 1]`` when ``spatial_predicate="area_overlap"``.
        include_geometry: If ``True``, return a ``GeoDataFrame`` with EPSG:4326 geometries.
        keep_tiger_fields: If ``True``, include all TIGER/Line DBF attributes.
        max_concurrency: Maximum concurrent TIGER/Line downloads (defaults to ``8``).
        max_retries: Maximum retries for transient HTTP/streaming failures (defaults to ``3``).

    Returns:
        Union[list[str], pandas.DataFrame, geopandas.GeoDataFrame]: List of GEOID strings when both ``include_geometry`` and ``keep_tiger_fields`` are ``False``, a ``DataFrame`` when only ``keep_tiger_fields`` is ``True``, or a ``GeoDataFrame`` in ``EPSG:4326`` when ``include_geometry`` is ``True``.
    """
    polygon_str = _internal._normalize_polygon(polygon)
    result = _internal._require_api().resolve_geoids_python(
        year,
        polygon_str,
        output_resolution,
        spatial_predicate,
        min_overlap,
        include_geometry,
        keep_tiger_fields,
        max_concurrency,
        max_retries,
    )
    if not include_geometry and not keep_tiger_fields:
        return list(result)
    if not include_geometry:
        pd = _internal._require_pandas()
        df = pd.DataFrame.from_records(result)
        if df.empty:
            return pd.DataFrame({"geoid": pd.Series(dtype="str")})
        return df
    gpd, pd, _shapely, wkt = _internal._require_geo()
    df = pd.DataFrame.from_records(result)
    if not df.empty:
        df["geometry"] = df.geometry.apply(wkt.loads)
    else:
        df = pd.DataFrame({"geoid": pd.Series(dtype="str"), "geometry": pd.Series(dtype="object")})
    return gpd.GeoDataFrame(df, geometry="geometry", crs="EPSG:4326")
