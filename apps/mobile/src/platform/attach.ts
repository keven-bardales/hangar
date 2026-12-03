import * as DocumentPicker from 'expo-document-picker';
import { File } from 'expo-file-system';
import { manipulateAsync, SaveFormat } from 'expo-image-manipulator';
import * as ImagePicker from 'expo-image-picker';
import { Platform } from 'react-native';

/** What the server takes in one upload, kept under its 12 MB body limit after base64. */
export const MAX_FILE_BYTES = 9 * 1024 * 1024;
/** A phone photo shrunk to this width is still readable and uploads in a second. */
const PHOTO_WIDTH = 1600;

export interface Picked {
  name: string;
  /** Base64 without the `data:` prefix. */
  data: string;
  /** A small URI to preview the picture in the pending bubble. */
  preview?: string;
}

export class TooBig extends Error {}

async function shrink(uri: string, width: number | undefined): Promise<Picked> {
  const actions = width && width > PHOTO_WIDTH ? [{ resize: { width: PHOTO_WIDTH } }] : [];
  const out = await manipulateAsync(uri, actions, { compress: 0.85, format: SaveFormat.JPEG, base64: true });
  return { name: 'foto-' + Date.now() + '.jpg', data: out.base64 ?? '', preview: out.uri };
}

/** A picture from the library or the camera, shrunk to a JPEG. Null when he cancels. */
export async function pickPhoto(camera: boolean): Promise<Picked | null> {
  if (camera) {
    const permission = await ImagePicker.requestCameraPermissionsAsync();
    if (!permission.granted) return null;
  }
  const options: ImagePicker.ImagePickerOptions = { mediaTypes: ['images'], quality: 1 };
  const result = camera
    ? await ImagePicker.launchCameraAsync(options)
    : await ImagePicker.launchImageLibraryAsync(options);
  if (result.canceled || !result.assets.length) return null;
  const asset = result.assets[0];
  return shrink(asset.uri, asset.width);
}

function dataOf(uri: string): string {
  const comma = uri.indexOf(',');
  return uri.startsWith('data:') && comma > 0 ? uri.slice(comma + 1) : uri;
}

/** Any file, sent as it is. Throws TooBig past the limit. */
export async function pickFile(): Promise<Picked | null> {
  const result = await DocumentPicker.getDocumentAsync({ copyToCacheDirectory: true, base64: true });
  if (result.canceled || !result.assets.length) return null;
  const asset = result.assets[0];
  if (asset.size && asset.size > MAX_FILE_BYTES) throw new TooBig();
  if (Platform.OS === 'web') return { name: asset.name, data: dataOf(asset.uri) };
  const data = await new File(asset.uri).base64();
  return { name: asset.name, data };
}
