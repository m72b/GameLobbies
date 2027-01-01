// Default theme, settings and game page customization.

import type { AppBackground, AppLogo, GamePageCustom, Settings, ThemeTokens } from './types'
export const defaultTheme: ThemeTokens = { name:'Game Lobby Dark',bg:'#141415',surface:'#19191b',surface2:'#232325',accent:'#75d18a',text:'#ededed',muted:'#85858b',radius:'12px',gap:'16px',font:'"Segoe UI Variable Text","Segoe UI",sans-serif',hover:'lift',backgroundImage:undefined }
export const defaultBackground: AppBackground = { kind:'theme',color:'#1b2030',color2:'#2a1b30',angle:135,image:'',dim:85 }
export const defaultLogo: AppLogo = { kind:'accent',color:'#34d17a',color2:'#16a34a',angle:90,image:'' }
export const defaultSettings: Settings = { scanIntervalHours:0,posterWidth:172,showBadges:true,animations:true,tracking:true,steamGridDbAutoFetch:true,showOnlyInstalled:true,steamGridDbStyles:[],steamGridDbAnimated:false,steamGridDbNsfw:false,steamGridDbHumor:false,detectExternalLaunches:true,suggestUnknownGames:true,trackingExcludedGameIds:[],autoCheckUpdates:true,minimizeOnLaunch:true,launchOnBoot:false,minimizeToTray:false,closeToTray:false,motion:'system',disabledStores:[],wikimediaEnabled:true,achievementNotifications:true,gridDensity:'default',language:'system',accentColor:'theme',background:defaultBackground,logo:defaultLogo,backlogAutoPlaying:true,watchFolders:true,controllerButtons:'auto',controllerSwapConfirm:false,theme:defaultTheme }
export const defaultGamePageCustom: GamePageCustom = { logoPosition: 'bottom-left', logoScale: 1 }
