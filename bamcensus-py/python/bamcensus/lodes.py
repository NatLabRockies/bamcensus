from __future__ import annotations

from collections.abc import Iterable
from typing import TYPE_CHECKING, Any, Optional, Union

from . import _internal

if TYPE_CHECKING:
    import geopandas as gpd
    import pandas as pd


def run_wac_tiger(
    year: int,
    *,
    geoids: Optional[Union[str, Iterable[str]]] = None,
    polygon: Optional[Any] = None,
    spatial_predicate: Optional[str] = None,
    min_overlap: Optional[float] = None,
    output_resolution: Optional[str] = None,
    wac_segments: Optional[Union[str, Iterable[str]]] = None,
    edition: Optional[str] = None,
    segment: Optional[str] = None,
    job_type: Optional[str] = None,
    fallback_policy: Optional[str] = None,
    keep_tiger_fields: Optional[bool] = None,
    strict: Optional[bool] = None,
    max_retries: Optional[int] = None,
    **kwds: Any,
) -> gpd.GeoDataFrame:
    """Query LODES Workplace Area Characteristics (WAC) + TIGER/Line geometries.

    Args:
        year: Target LODES and TIGER/Line vintage year.
        geoids: Comma-separated GEOID string or iterable of GEOIDs (defaults to all states; mutually exclusive with ``polygon``).
        polygon: Study area polygon as WKT/GeoJSON/file path, Shapely geometry, GeoDataFrame/GeoSeries, or GeoJSON mapping.
        spatial_predicate: Predicate for ``polygon`` queries: ``"intersects"`` (default), ``"centroid_within"``, ``"within"``, or ``"area_overlap:<fraction>"``.
        min_overlap: Overlap fraction in ``(0, 1]`` when ``spatial_predicate="area_overlap"``.
        output_resolution: Target ``GeoidType`` for aggregation (e.g., ``"census_tract"``, ``"block_group"``, ``"block"``).
        wac_segments: WAC job segments as a comma-separated string or iterable (defaults to ``"C000"``).
        edition: LODES edition (``"lodes6"``, ``"lodes7"``, or ``"lodes8"``).
        segment: Workforce segment (``"s000"``, ``"sa01"``–``"sa03"``, ``"se01"``–``"se03"``, ``"si01"``–``"si03"``).
        job_type: LODES job type (``"jt00"``–``"jt05"``).
        fallback_policy: Unavailable state/year fallback policy (e.g., ``"fail_always"``, ``"try_2_years_back"``).
        keep_tiger_fields: Whether to retain all TIGER/Line DBF attributes on output rows.
        strict: Require SHA-256 checksum verification (fails if ``.sha256sum`` is missing or on LODES7/earlier).
        max_retries: Maximum retries for transient HTTP/streaming failures (defaults to ``3``).
        **kwds: Additional keyword aliases forwarded to the native layer (e.g., ``wildcard``, ``jobtype``).

    Returns:
        geopandas.GeoDataFrame: Joined rows in ``EPSG:4326`` with ``source_year``, ``geoid``, ``segment``, ``value``, and ``geometry``.
    """
    all_kwds: dict[str, Any] = {
        "geoids": geoids,
        "polygon": polygon,
        "spatial_predicate": spatial_predicate,
        "min_overlap": min_overlap,
        "output_resolution": output_resolution,
        "wac_segments": wac_segments,
        "edition": edition,
        "segment": segment,
        "job_type": job_type,
        "fallback_policy": fallback_policy,
        "keep_tiger_fields": keep_tiger_fields,
        "strict": strict,
        "max_retries": max_retries,
        **kwds,
    }
    normalized = _internal._normalize_kwargs(all_kwds)
    data = _internal._require_api().run_wac_tiger_python(year, **normalized)
    return _internal._records_to_geodataframe(data)


def run_rac_tiger(
    year: int,
    *,
    geoids: Optional[Union[str, Iterable[str]]] = None,
    polygon: Optional[Any] = None,
    spatial_predicate: Optional[str] = None,
    min_overlap: Optional[float] = None,
    output_resolution: Optional[str] = None,
    rac_segments: Optional[Union[str, Iterable[str]]] = None,
    edition: Optional[str] = None,
    segment: Optional[str] = None,
    job_type: Optional[str] = None,
    fallback_policy: Optional[str] = None,
    keep_tiger_fields: Optional[bool] = None,
    strict: Optional[bool] = None,
    max_retries: Optional[int] = None,
    **kwds: Any,
) -> gpd.GeoDataFrame:
    """Query LODES 8 Residence Area Characteristics (RAC) + TIGER/Line geometries.

    Args:
        year: Target LODES and TIGER/Line vintage year.
        geoids: Comma-separated GEOID string or iterable of GEOIDs (defaults to all states; mutually exclusive with ``polygon``).
        polygon: Study area polygon as WKT/GeoJSON/file path, Shapely geometry, GeoDataFrame/GeoSeries, or GeoJSON mapping.
        spatial_predicate: Predicate for ``polygon`` queries: ``"intersects"`` (default), ``"centroid_within"``, ``"within"``, or ``"area_overlap:<fraction>"``.
        min_overlap: Overlap fraction in ``(0, 1]`` when ``spatial_predicate="area_overlap"``.
        output_resolution: Target ``GeoidType`` for aggregation (e.g., ``"census_tract"``, ``"block_group"``, ``"block"``).
        rac_segments: RAC job segments as a comma-separated string or iterable (defaults to ``"C000"``).
        edition: LODES edition (RAC supports ``"lodes8"``).
        segment: Workforce segment (``"s000"``, ``"sa01"``–``"sa03"``, ``"se01"``–``"se03"``, ``"si01"``–``"si03"``).
        job_type: LODES job type (``"jt00"``–``"jt05"``).
        fallback_policy: Unavailable state/year fallback policy (e.g., ``"fail_always"``, ``"try_2_years_back"``).
        keep_tiger_fields: Whether to retain all TIGER/Line DBF attributes on output rows.
        strict: Require SHA-256 checksum verification (fails if ``.sha256sum`` is missing).
        max_retries: Maximum retries for transient HTTP/streaming failures (defaults to ``3``).
        **kwds: Additional keyword aliases forwarded to the native layer (e.g., ``wildcard``, ``jobtype``).

    Returns:
        geopandas.GeoDataFrame: Joined rows in ``EPSG:4326`` with ``source_year``, ``geoid``, ``segment``, ``value``, and ``geometry``.
    """
    all_kwds: dict[str, Any] = {
        "geoids": geoids,
        "polygon": polygon,
        "spatial_predicate": spatial_predicate,
        "min_overlap": min_overlap,
        "output_resolution": output_resolution,
        "rac_segments": rac_segments,
        "edition": edition,
        "segment": segment,
        "job_type": job_type,
        "fallback_policy": fallback_policy,
        "keep_tiger_fields": keep_tiger_fields,
        "strict": strict,
        "max_retries": max_retries,
        **kwds,
    }
    normalized = _internal._normalize_kwargs(all_kwds)
    data = _internal._require_api().run_rac_tiger_python(year, **normalized)
    return _internal._records_to_geodataframe(data)


def run_od_tiger(
    year: int,
    *,
    geoids: Optional[Union[str, Iterable[str]]] = None,
    polygon: Optional[Any] = None,
    spatial_predicate: Optional[str] = None,
    min_overlap: Optional[float] = None,
    output_resolution: Optional[str] = None,
    od_segments: Optional[Union[str, Iterable[str]]] = None,
    edition: Optional[str] = None,
    od_part: Optional[str] = None,
    job_type: Optional[str] = None,
    join: Optional[str] = None,
    fallback_policy: Optional[str] = None,
    keep_tiger_fields: Optional[bool] = None,
    strict: Optional[bool] = None,
    max_retries: Optional[int] = None,
    **kwds: Any,
) -> Union[gpd.GeoDataFrame, pd.DataFrame]:
    """Query LODES 8 Origin-Destination (OD) commuter flows + TIGER/Line geometries.

    Args:
        year: Target LODES and TIGER/Line vintage year.
        geoids: Comma-separated GEOID string or iterable of GEOIDs (defaults to all states; mutually exclusive with ``polygon``).
        polygon: Study area polygon as WKT/GeoJSON/file path, Shapely geometry, GeoDataFrame/GeoSeries, or GeoJSON mapping.
        spatial_predicate: Predicate for ``polygon`` queries: ``"intersects"`` (default), ``"centroid_within"``, ``"within"``, or ``"area_overlap:<fraction>"``.
        min_overlap: Overlap fraction in ``(0, 1]`` when ``spatial_predicate="area_overlap"``.
        output_resolution: Target ``GeoidType`` for aggregation (e.g., ``"census_tract"``, ``"block_group"``, ``"block"``).
        od_segments: OD job segments as a comma-separated string or iterable (defaults to ``"S000"``).
        edition: LODES edition (OD supports ``"lodes8"``).
        od_part: OD part keyed by workplace state: ``"main"`` (default, in-state) or ``"aux"`` (out-of-state home, in-state work).
        job_type: LODES job type (``"jt00"``–``"jt05"``).
        join: Endpoint(s) to join with TIGER geometries: ``"destination"`` (default), ``"origin"``, or ``"both"``.
        fallback_policy: Unavailable state/year fallback policy (e.g., ``"fail_always"``, ``"try_2_years_back"``).
        keep_tiger_fields: Whether to retain all TIGER/Line DBF attributes on output rows.
        strict: Require SHA-256 checksum verification (fails if ``.sha256sum`` is missing).
        max_retries: Maximum retries for transient HTTP/streaming failures (defaults to ``3``).
        **kwds: Additional keyword aliases forwarded to the native layer (e.g., ``wildcard``, ``part``, ``jobtype``).

    Returns:
        Union[geopandas.GeoDataFrame, pandas.DataFrame]: Joined OD flows in ``EPSG:4326`` (or an empty ``DataFrame`` when no rows match).
    """
    all_kwds: dict[str, Any] = {
        "geoids": geoids,
        "polygon": polygon,
        "spatial_predicate": spatial_predicate,
        "min_overlap": min_overlap,
        "output_resolution": output_resolution,
        "od_segments": od_segments,
        "edition": edition,
        "od_part": od_part,
        "job_type": job_type,
        "join": join,
        "fallback_policy": fallback_policy,
        "keep_tiger_fields": keep_tiger_fields,
        "strict": strict,
        "max_retries": max_retries,
        **kwds,
    }
    normalized = _internal._normalize_kwargs(all_kwds)
    data = _internal._require_api().run_od_tiger_python(year, **normalized)
    gpd, pd, _shapely, wkt = _internal._require_geo()
    df = pd.DataFrame.from_records(data)
    if df.empty:
        return df
    has_origin = "origin_geometry" in df.columns
    has_dest = "destination_geometry" in df.columns
    if has_origin:
        df["origin_geometry"] = df["origin_geometry"].apply(wkt.loads)
    if has_dest:
        df["destination_geometry"] = df["destination_geometry"].apply(wkt.loads)
    if has_origin and not has_dest:
        return gpd.GeoDataFrame(df, geometry="origin_geometry", crs="EPSG:4326")
    if has_dest and not has_origin:
        return gpd.GeoDataFrame(df, geometry="destination_geometry", crs="EPSG:4326")
    if has_dest and has_origin:
        return gpd.GeoDataFrame(df, geometry="destination_geometry", crs="EPSG:4326")
    return df
